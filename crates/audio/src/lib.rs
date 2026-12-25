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
    BufferSize, OutputCallbackInfo, SampleRate, Stream, StreamConfig, StreamInstant, SupportedBufferSize,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use ryg_chart::{Beat, BgmAction, Chart, Note, SampleId, Sound, Timing};
use web_time::Instant;

use crate::mixer::{Action, Frame, Mixer};

/// Time between the start of the output and the start of the chart, for the player to get ready.
const LEAD_IN: Duration = Duration::from_secs(2);

/// Frames per device callback. The device keeps two of them queued, so a key press sounds after two to three. Halving it lets
/// the output run dry on a loaded machine. The browser runs the callback on its main thread between animation frames, so it
/// needs enough audio ahead to outlast one.
const BUFFER_SIZE: u32 = if cfg!(target_arch = "wasm32") { 1024 } else { 512 };

/// Time in which the clock closes most of its distance to the position the device reports.
const CLOCK_SETTLING: Duration = Duration::from_millis(500);

/// Level of a sample at full volume. Charts stack many samples mastered at full scale, which would distort when added up;
/// the synthesizer leaves the same headroom by default.
const SAMPLE_LEVEL: f32 = 0.5;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the chart plays MIDI notes, which need a SoundFont (.sf2)")]
    SoundFontRequired,
    #[error("cannot load the SoundFont: {0}")]
    SoundFont(#[from] rustysynth::SoundFontError),
    #[error("cannot start the MIDI synthesizer: {0}")]
    Synthesizer(#[from] rustysynth::SynthesizerError),
    #[error("no audio output device")]
    NoDevice,
    #[error("audio output: {0}")]
    Output(#[from] cpal::Error),
}

/// What the latest device callback rendered.
#[derive(Clone, Copy)]
struct Progress {
    /// First frame of the rendered buffer.
    frame: u64,
    /// When the device plays that frame.
    playback: StreamInstant,
    /// Whether nothing is left to play after the buffer.
    idle: bool,
}

/// The sound of one chart, playing its bgm by itself.
pub struct Audio {
    stream: Stream,
    sample_rate: SampleRate,
    actions: Sender<Action>,
    progress: Arc<Mutex<Option<Progress>>>,
    clock: Clock,
}

impl Audio {
    /// Prepares the output, silent until `start`. `soundfont` is the contents of an .sf2 file.
    pub fn new(chart: &Chart, soundfont: Option<&[u8]>, volume: f32) -> Result<Self, Error> {
        let mut sounds = chart
            .notes
            .iter()
            .filter_map(|note| note.sound)
            .chain(chart.bgm.iter().filter_map(|event| match event.action {
                BgmAction::Play(sound) => Some(sound),
                BgmAction::Midi { .. } => None,
            }));
        if soundfont.is_none() && sounds.any(|sound| matches!(sound, Sound::MidiNote { .. })) {
            return Err(Error::SoundFontRequired);
        }

        let device = cpal::default_host().default_output_device().ok_or(Error::NoDevice)?;
        let supported = device.default_output_config()?;
        let sample_rate = supported.sample_rate();
        let config = StreamConfig {
            channels: 2,
            sample_rate,
            buffer_size: match *supported.buffer_size() {
                SupportedBufferSize::Range { min, max } => BufferSize::Fixed(BUFFER_SIZE.clamp(min, max)),
                SupportedBufferSize::Unknown => BufferSize::Default,
            },
        };

        let synthesizer = soundfont.map(|soundfont| synthesizer(soundfont, sample_rate)).transpose()?;
        let mut mixer = Mixer::new(decode_samples(chart, sample_rate), synthesizer, volume);
        for event in &chart.bgm {
            let time = LEAD_IN.as_secs_f64() + chart.timing.time_at(event.beat);
            let action = match event.action {
                BgmAction::Play(sound) => play_action(sound, &chart.timing, event.beat, sample_rate),
                BgmAction::Midi { channel, message } => Action::Midi { channel, message },
            };
            mixer.schedule(frames(time, sample_rate), action);
        }

        let (actions, requested_actions) = mpsc::channel();
        let progress = Arc::new(Mutex::new(None));
        let callback_progress = progress.clone();
        let stream = device.build_output_stream(
            config,
            move |out: &mut [f32], info: &OutputCallbackInfo| {
                for action in requested_actions.try_iter() {
                    mixer.perform(action);
                }
                let frame = mixer.frame();
                mixer.render(out.as_chunks_mut().0);
                // The callback must not wait; when the reader holds the lock, the next callback brings it up to date.
                if let Ok(mut progress) = callback_progress.try_lock() {
                    *progress = Some(Progress {
                        frame,
                        playback: info.timestamp().playback,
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
            actions,
            progress,
            clock: Clock::new(),
        })
    }

    pub fn start(&self) -> Result<(), Error> {
        Ok(self.stream.play()?)
    }

    /// Song time in seconds from the start of the chart, negative during the lead-in: the position being heard now, so it
    /// already includes the output latency. Never goes back.
    pub fn time(&mut self) -> f64 {
        let Some(Progress { frame, playback, .. }) = *self.progress.lock().expect("the callback does not panic") else {
            return -LEAD_IN.as_secs_f64();
        };
        let now = self.stream.now();
        let since_playback = now.duration_since(playback).as_secs_f64() - playback.duration_since(now).as_secs_f64();
        let position = frame as f64 / f64::from(self.sample_rate) + since_playback;

        self.clock.follow(position, Instant::now()) - LEAD_IN.as_secs_f64()
    }

    /// Whether the bgm is over and every voice has ended.
    pub fn is_finished(&self) -> bool {
        self.progress
            .lock()
            .expect("the callback does not panic")
            .is_some_and(|progress| progress.idle)
    }

    /// Plays the sound of `note` as soon as possible.
    pub fn play(&self, note: &Note, timing: &Timing) {
        if let Some(sound) = note.sound {
            self.request(play_action(sound, timing, note.beat, self.sample_rate));
        }
    }

    /// Stops the sound of `note`.
    pub fn cut(&self, note: &Note) {
        match note.sound {
            Some(Sound::Sample { voice, .. }) => self.request(Action::CutVoice(voice)),
            Some(Sound::MidiNote { channel, key, .. }) => self.request(Action::CutNote { channel, key }),
            None => {}
        }
    }

    fn request(&self, action: Action) {
        self.actions.send(action).expect("the stream owns the receiver");
    }
}

/// Follows the position reported by the device, which may advance in steps (by 10 ms in browsers) or jitter, with the
/// steady pace of the monotonic clock.
struct Clock {
    origin: Instant,
    /// Position minus monotonic time, and the monotonic time it was updated at.
    offset: Option<(f64, f64)>,
    position: f64,
}

impl Clock {
    fn new() -> Self {
        Self {
            origin: Instant::now(),
            offset: None,
            position: 0.0,
        }
    }

    fn follow(&mut self, reported: f64, now: Instant) -> f64 {
        let now = now.duration_since(self.origin).as_secs_f64();
        let target = reported - now;
        let offset = self.offset.map_or(target, |(offset, updated)| {
            offset + (target - offset) * (1.0 - (-(now - updated) / CLOCK_SETTLING.as_secs_f64()).exp())
        });
        self.offset = Some((offset, now));
        self.position = self.position.max(now + offset);

        self.position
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

fn frames(seconds: f64, sample_rate: SampleRate) -> u64 {
    (seconds * f64::from(sample_rate)).round() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_advances_evenly_over_a_position_reported_in_steps() {
        let mut clock = Clock::new();
        let start = clock.origin;
        let step = 0.010;

        // Read every 7 ms, starting 3 s into the stream.
        let times: Vec<f64> = (0..1000)
            .map(|read| {
                let elapsed = f64::from(read) * 0.007;
                let reported = 3.0 + (elapsed / step).floor() * step;
                clock.follow(reported, start + Duration::from_secs_f64(elapsed))
            })
            .collect();

        for (read, pair) in times.windows(2).enumerate().skip(300) {
            assert!((pair[1] - pair[0] - 0.007).abs() < 0.0003, "read {read}: {pair:?}");
        }
        // The reported position lags the real one by half a step on average.
        let last = 3.0 + 999.0 * 0.007;
        assert!((last - step / 2.0 - times[999]).abs() < 0.001);
    }

    #[test]
    fn clock_never_goes_back() {
        let mut clock = Clock::new();
        let start = clock.origin;

        assert_eq!(clock.follow(5.0, start), 5.0);
        assert_eq!(clock.follow(1.0, start + Duration::from_secs(1)), 5.0);
    }
}
