//! Owns the output device: mixes the samples and MIDI of a chart and tells the song time from what the device is playing.

mod decode;
mod mixer;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        mpsc::{self, Sender},
    },
    time::Duration,
};

use cpal::{
    BufferSize, OutputCallbackInfo, OutputStreamTimestamp, SampleRate, Stream, StreamConfig, SupportedBufferSize,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use ryg_chart::{Beat, BgmAction, Chart, Note, SampleId, Sound, Timing};
use web_time::Instant;

use crate::mixer::{Action, Frame, Mixer};

/// Frames per device callback. The device keeps two of them queued, so a key press sounds after two to three. Halving it lets
/// the output run dry on a loaded machine. The browser runs the callback on its main thread between animation frames, so it
/// needs enough audio ahead to outlast one.
const BUFFER_SIZE: u32 = if cfg!(target_arch = "wasm32") { 1024 } else { 512 };

/// `BUFFER_SIZE` for a PulseAudio server, which queues more audio of its own.
#[cfg(target_os = "linux")]
const PULSEAUDIO_BUFFER_SIZE: u32 = 256;

/// Time in which the clock closes most of its distance to the position the device reports.
const CLOCK_SETTLING: Duration = Duration::from_millis(500);

/// Plays the MIDI notes unless another SoundFont is given. Its origin and licence are in the file next to it.
const SOUNDFONT: &[u8] = include_bytes!("../assets/1mgm.sf2");

/// Level of a sample at full volume. Charts stack many samples mastered at full scale, which would distort when added up;
/// the synthesizer leaves the same headroom by default.
const SAMPLE_LEVEL: f32 = 0.5;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot load the SoundFont: {0}")]
    SoundFont(#[from] rustysynth::SoundFontError),
    #[error("cannot start the MIDI synthesizer: {0}")]
    Synthesizer(#[from] rustysynth::SynthesizerError),
    #[error("no audio output device")]
    NoDevice,
    #[error("audio output: {0}")]
    Output(#[from] cpal::Error),
}

/// State as of the latest device callback.
#[derive(Clone, Copy)]
struct Progress {
    /// Which run this is about. One ends when the song is started over or resumed.
    run: u32,
    clock: Clock,
    /// Whether nothing is left to play after the buffer it rendered.
    idle: bool,
}

enum Request {
    Perform(Action),
    SetVolume(f32),
    /// To play `bgm`, pairs of a frame and what happens there, beginning at `frame`.
    Restart {
        frame: i64,
        bgm: Vec<(i64, Action)>,
    },
    Pause,
    /// To go on at `frame`.
    Resume {
        frame: i64,
    },
}

/// The sound of one chart, playing its bgm by itself.
pub struct Audio {
    stream: Stream,
    sample_rate: SampleRate,
    /// The position at which the current run begins.
    start: f64,
    /// The position to stay at until the song goes on.
    paused_at: Option<f64>,
    requests: Sender<Request>,
    run: u32,
    /// `None` until the output has started. About an earlier run until the output has got to a restart.
    progress: Arc<Mutex<Option<Progress>>>,
}

impl Audio {
    /// Prepares the output, silent until `start`. `soundfont` is the contents of an .sf2 file to use instead of the built-in one,
    /// `start` the position to begin at, negative for silence before the start of the chart.
    pub fn new(chart: &Chart, soundfont: Option<&[u8]>, volume: f32, start: f64) -> Result<Self, Error> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or(Error::NoDevice)?;
        let supported = device.default_output_config()?;
        let sample_rate = supported.sample_rate();
        let buffer_size = match host.id() {
            #[cfg(target_os = "linux")]
            cpal::HostId::PulseAudio => PULSEAUDIO_BUFFER_SIZE,
            _ => BUFFER_SIZE,
        };
        let config = StreamConfig {
            channels: 2,
            sample_rate,
            buffer_size: match *supported.buffer_size() {
                SupportedBufferSize::Range { min, max } => BufferSize::Fixed(buffer_size.clamp(min, max)),
                SupportedBufferSize::Unknown => BufferSize::Default,
            },
        };

        let synthesizer = synthesizer(soundfont.unwrap_or(SOUNDFONT), sample_rate)?;
        let mut mixer = Mixer::new(decode_samples(chart, sample_rate), synthesizer, volume, frames(start, sample_rate));
        for (frame, action) in bgm(chart, sample_rate) {
            mixer.schedule(frame, action);
        }

        let (requests, received_requests) = mpsc::channel();
        let progress = Arc::new(Mutex::new(None));
        let callback_progress = progress.clone();
        let mut run = 0;
        let mut clock = None;
        let stream = device.build_output_stream(
            config,
            move |out: &mut [f32], info: &OutputCallbackInfo| {
                for request in received_requests.try_iter() {
                    match request {
                        Request::Perform(action) => mixer.perform(action),
                        Request::SetVolume(volume) => mixer.set_volume(volume),
                        Request::Restart { frame, bgm } => {
                            mixer.reset(frame);
                            for (frame, action) in bgm {
                                mixer.schedule(frame, action);
                            }
                            run += 1;
                            clock = None;
                        }
                        Request::Pause => mixer.pause(),
                        Request::Resume { frame } => {
                            mixer.resume(frame);
                            run += 1;
                            clock = None;
                        }
                    }
                }
                // Measured here, as the clock of a browser advances in steps, just before it calls back.
                let OutputStreamTimestamp { callback, playback } = info.timestamp();
                // Negative while the output catches up after the callback was held up for longer than the queue lasts.
                let queued = playback.duration_since(callback).as_secs_f64() - callback.duration_since(playback).as_secs_f64();
                let position = mixer.frame() as f64 / f64::from(sample_rate) - queued;
                let clock = clock.insert(Clock::follow(clock, position, Instant::now()));
                mixer.render(out.as_chunks_mut().0);
                // The callback must not wait; when the reader holds the lock, the next callback brings it up to date.
                if let Ok(mut progress) = callback_progress.try_lock() {
                    *progress = Some(Progress {
                        run,
                        clock: *clock,
                        idle: mixer.is_idle(),
                    });
                }
            },
            |error| tracing::error!("audio output: {error}"),
            None,
        )?;

        Ok(Self {
            stream,
            sample_rate,
            start,
            paused_at: None,
            requests,
            run: 0,
            progress,
        })
    }

    pub fn start(&self) -> Result<(), Error> {
        Ok(self.stream.play()?)
    }

    pub fn set_volume(&self, volume: f32) {
        self.request(Request::SetVolume(volume));
    }

    /// Starts `chart`, which has to be the one given to `new`, over at the position `start`.
    pub fn restart(&mut self, chart: &Chart, start: f64) {
        self.begin(start);
        self.request(Request::Restart {
            frame: frames(start, self.sample_rate),
            bgm: bgm(chart, self.sample_rate),
        });
    }

    /// Stands still from `at` on. The sound ends as soon as possible.
    pub fn pause(&mut self, at: Instant) {
        self.paused_at = Some(self.time_at(at));
        self.request(Request::Pause);
    }

    /// Goes on from the position `start`, which is before the pause, in silence up to where the sound ended.
    pub fn resume(&mut self, start: f64) {
        self.begin(start);
        self.request(Request::Resume {
            frame: frames(start, self.sample_rate),
        });
    }

    pub fn is_paused(&self) -> bool {
        self.paused_at.is_some()
    }

    /// The position in seconds from the start of the chart that is heard at `at`, negative before it. As it is what is
    /// heard, it already includes the output latency.
    pub fn time_at(&self, at: Instant) -> f64 {
        self.paused_at
            .or_else(|| Some(self.progress()?.clock.position_at(at)))
            .unwrap_or(self.start)
    }

    /// Whether the bgm is over and every voice has ended.
    pub fn is_finished(&self) -> bool {
        self.progress().is_some_and(|progress| progress.idle)
    }

    /// Plays the sound of `note` as soon as possible.
    pub fn play(&self, note: &Note, timing: &Timing) {
        if let Some(sound) = note.sound {
            self.request(Request::Perform(play_action(sound, timing, note.beat, self.sample_rate)));
        }
    }

    /// Stops the sound of `note`.
    pub fn cut(&self, note: &Note) {
        match note.sound {
            Some(Sound::Sample { voice, .. }) => self.request(Request::Perform(Action::CutVoice(voice))),
            Some(Sound::MidiNote { channel, key, .. }) => self.request(Request::Perform(Action::CutNote { channel, key })),
            None => {}
        }
    }

    fn begin(&mut self, start: f64) {
        self.run += 1;
        self.start = start;
        self.paused_at = None;
    }

    /// `None` until the output has got to the current run.
    fn progress(&self) -> Option<Progress> {
        let progress = *self.progress.lock().expect("the callback does not panic");

        progress.filter(|progress| progress.run == self.run)
    }

    fn request(&self, request: Request) {
        self.requests.send(request).expect("the stream owns the receiver");
    }
}

/// Maps moments to positions in the output. The position reported by the device may jitter, so it is followed with the steady
/// pace of the monotonic clock.
#[derive(Clone, Copy)]
struct Clock {
    /// `position` was heard at `updated`.
    position: f64,
    updated: Instant,
}

impl Clock {
    /// The clock after the device has reported to be at `reported` at the moment `now`.
    fn follow(previous: Option<Self>, reported: f64, now: Instant) -> Self {
        let position = previous.map_or(reported, |clock| {
            let expected = clock.position_at(now);
            let elapsed = now.duration_since(clock.updated).as_secs_f64();
            expected + (reported - expected) * (1.0 - (-elapsed / CLOCK_SETTLING.as_secs_f64()).exp())
        });

        Self { position, updated: now }
    }

    fn position_at(&self, at: Instant) -> f64 {
        self.position + at.saturating_duration_since(self.updated).as_secs_f64() - self.updated.saturating_duration_since(at).as_secs_f64()
    }
}

fn synthesizer(soundfont: &[u8], sample_rate: SampleRate) -> Result<Synthesizer, Error> {
    let mut settings = SynthesizerSettings::new(sample_rate as i32);
    // Messages take effect at block boundaries.
    settings.block_size = 16;
    settings.maximum_polyphony = 256;

    Ok(Synthesizer::new(&Arc::new(SoundFont::new(&mut &*soundfont)?), &settings)?)
}

/// Samples that cannot be decoded are left out, which keeps them silent.
fn decode_samples(chart: &Chart, sample_rate: SampleRate) -> HashMap<SampleId, Box<[Frame]>> {
    chart
        .samples
        .iter()
        .filter_map(|(&id, file)| match decode::decode(file, sample_rate) {
            Ok(frames) => Some((id, frames)),
            Err(error) => {
                tracing::warn!("sample {} stays silent: {error}", id.0);
                None
            }
        })
        .collect()
}

/// The bgm of `chart` as pairs of a frame and what happens there.
fn bgm(chart: &Chart, sample_rate: SampleRate) -> Vec<(i64, Action)> {
    chart
        .bgm
        .iter()
        .map(|event| {
            let action = match event.action {
                BgmAction::Play(sound) => play_action(sound, &chart.timing, event.beat, sample_rate),
                BgmAction::Midi { channel, message } => Action::Midi { channel, message },
            };
            (frames(chart.timing.time_at(event.beat), sample_rate), action)
        })
        .collect()
}

fn play_action(sound: Sound, timing: &Timing, beat: Beat, sample_rate: SampleRate) -> Action {
    match sound {
        // Panning attenuates the far side only, so that a centred sample plays at its own level.
        Sound::Sample { id, voice, volume, pan } => {
            let level = SAMPLE_LEVEL * volume;
            Action::PlaySample {
                id,
                voice,
                gain: [level * (1.0 - pan).min(1.0), level * (1.0 + pan).min(1.0)],
            }
        }
        Sound::MidiNote {
            channel,
            key,
            velocity,
            length,
        } => Action::PlayNote {
            channel,
            key,
            velocity,
            length: frames(timing.time_at(beat + length) - timing.time_at(beat), sample_rate),
        },
    }
}

fn frames(seconds: f64, sample_rate: SampleRate) -> i64 {
    (seconds * f64::from(sample_rate)).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_runs_evenly_through_jittering_reports() {
        let start = Instant::now();
        let period = 0.010;

        // The device reports each period of 10 ms by turns 2 ms early and late, starting 3 s into the stream.
        let mut clock = None;
        for callback in 0..1000 {
            let elapsed = f64::from(callback) * period;
            let jitter = if callback % 2 == 0 { 0.002 } else { -0.002 };
            clock = Some(Clock::follow(clock, 3.0 + elapsed + jitter, start + Duration::from_secs_f64(elapsed)));

            if callback > 300 {
                let position = clock.unwrap().position_at(start + Duration::from_secs_f64(elapsed + 0.004));
                assert!((position - 3.0 - elapsed - 0.004).abs() < 0.0001, "callback {callback}: {position}");
            }
        }
    }

    #[test]
    fn clock_tells_the_position_of_a_moment_before_its_last_update() {
        let start = Instant::now();
        let second = Duration::from_secs(1);
        let clock = Clock::follow(None, 5.0, start);
        let clock = Clock::follow(Some(clock), 6.0, start + second);

        assert_eq!(clock.position_at(start + second / 4), 5.25);
        assert_eq!(clock.position_at(start + second * 2), 7.0);
    }
}
