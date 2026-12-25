use std::{
    cmp::{Ordering, Reverse},
    collections::{BinaryHeap, HashMap},
};

use midly::{io::Cursor, live::LiveEvent};
use rustysynth::Synthesizer;
use ryg_chart::{MidiMessage, SampleId, VoiceId, u4, u7};

/// Left and right sample.
pub type Frame = [f32; 2];

/// Longest stretch rendered at once.
const BLOCK_SIZE: usize = 256;

/// Most the volume changes from one frame to the next, as a jump would click. From silence to full takes about 20 ms.
const VOLUME_SLOPE: f32 = 0.001;

pub enum Action {
    PlaySample {
        id: SampleId,
        voice: VoiceId,
        gain: Frame,
    },
    CutVoice(VoiceId),
    /// `length` is in frames.
    PlayNote {
        channel: u4,
        key: u7,
        velocity: u7,
        length: i64,
    },
    CutNote {
        channel: u4,
        key: u7,
    },
    Midi {
        channel: u4,
        message: MidiMessage,
    },
    /// The scheduled end of the note that `PlayNote` started as number `note`.
    EndNote {
        channel: u4,
        key: u7,
        note: u64,
    },
}

/// Ordered by `frame`, then by the order of scheduling.
struct Scheduled {
    frame: i64,
    order: u64,
    action: Action,
}

impl PartialEq for Scheduled {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Scheduled {}

impl PartialOrd for Scheduled {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Scheduled {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.frame, self.order).cmp(&(other.frame, other.order))
    }
}

struct Voice {
    id: VoiceId,
    sample: SampleId,
    /// The frame at which it starts or goes on.
    start: i64,
    position: usize,
    gain: Frame,
}

/// Renders samples and MIDI into one stream, starting everything scheduled at its exact frame.
pub struct Mixer {
    /// The next one to be rendered. Frame 0 is the start of the chart.
    frame: i64,
    is_paused: bool,
    /// Where it was paused. Until it gets there again, the synthesizer stands still.
    resume_frame: i64,
    volume: f32,
    /// Where the volume is on its way to `volume`.
    current_volume: f32,
    samples: HashMap<SampleId, Box<[Frame]>>,
    /// The sounding ones, at most one of each id.
    voices: Vec<Voice>,
    synthesizer: Synthesizer,
    /// The note each sounding key was last started by. As with voices, a key played again belongs to the new note, whose
    /// predecessor's scheduled end no longer applies.
    sounding: HashMap<(u4, u7), u64>,
    started_notes: u64,
    queue: BinaryHeap<Reverse<Scheduled>>,
    scheduled: u64,
}

impl Mixer {
    /// Starts at `frame`.
    pub fn new(samples: HashMap<SampleId, Box<[Frame]>>, synthesizer: Synthesizer, volume: f32, frame: i64) -> Self {
        Self {
            frame,
            is_paused: false,
            resume_frame: frame,
            volume,
            current_volume: volume,
            voices: Vec::new(),
            samples,
            synthesizer,
            sounding: HashMap::new(),
            started_notes: 0,
            queue: BinaryHeap::new(),
            scheduled: 0,
        }
    }

    pub fn frame(&self) -> i64 {
        self.frame
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
    }

    /// Stands still in silence until `resume` or `reset`.
    pub fn pause(&mut self) {
        self.is_paused = true;
    }

    /// Goes on at `frame`, which is before the pause. What was sounding then goes on when the frame of the pause comes again.
    pub fn resume(&mut self, frame: i64) {
        self.resume_frame = self.resume_frame.max(self.frame);
        for voice in &mut self.voices {
            voice.start = self.resume_frame;
        }
        self.frame = frame;
        self.is_paused = false;
    }

    /// Falls silent, forgets everything scheduled, and starts over at `frame`.
    pub fn reset(&mut self, frame: i64) {
        self.frame = frame;
        self.is_paused = false;
        self.resume_frame = frame;
        self.voices.clear();
        self.queue.clear();
        self.sounding.clear();
        self.synthesizer.reset();
    }

    /// Whether everything scheduled has happened and every voice has ended.
    pub fn is_idle(&self) -> bool {
        self.queue.is_empty() && self.voices.is_empty()
    }

    pub fn schedule(&mut self, frame: i64, action: Action) {
        self.queue.push(Reverse(Scheduled {
            frame,
            order: self.scheduled,
            action,
        }));
        self.scheduled += 1;
    }

    /// Performs `action` at the next frame to be rendered.
    pub fn perform(&mut self, action: Action) {
        match action {
            Action::PlaySample { id, voice, gain } => {
                self.perform(Action::CutVoice(voice));
                // A sample that could not be decoded is absent.
                if self.samples.contains_key(&id) {
                    self.voices.push(Voice {
                        id: voice,
                        sample: id,
                        start: self.frame,
                        position: 0,
                        gain,
                    });
                }
            }
            Action::CutVoice(id) => self.voices.retain(|voice| voice.id != id),
            Action::PlayNote {
                channel,
                key,
                velocity,
                length,
            } => {
                self.perform(Action::CutNote { channel, key });
                self.send(channel, MidiMessage::NoteOn { key, vel: velocity });
                let note = self.started_notes;
                self.started_notes += 1;
                self.sounding.insert((channel, key), note);
                let start = self.frame.max(self.resume_frame);
                self.schedule(start + length, Action::EndNote { channel, key, note });
            }
            Action::CutNote { channel, key } => {
                if self.sounding.remove(&(channel, key)).is_some() {
                    self.send(channel, MidiMessage::NoteOff { key, vel: u7::default() });
                }
            }
            Action::EndNote { channel, key, note } => {
                if self.sounding.get(&(channel, key)) == Some(&note) {
                    self.perform(Action::CutNote { channel, key });
                }
            }
            Action::Midi { channel, message } => self.send(channel, message),
        }
    }

    pub fn render(&mut self, mut out: &mut [Frame]) {
        if self.is_paused {
            out.fill([0.0; 2]);
            return;
        }
        while !out.is_empty() {
            while let Some(Reverse(next)) = self.queue.peek()
                && next.frame <= self.frame
            {
                let Reverse(due) = self.queue.pop().expect("just peeked");
                self.perform(due.action);
            }

            let next_action = self.queue.peek().map(|Reverse(next)| next.frame);
            let resume = (self.resume_frame > self.frame).then_some(self.resume_frame);
            let until_next = next_action.into_iter().chain(resume).min().map_or(i64::MAX, |next| next - self.frame);
            let length = (out.len().min(BLOCK_SIZE) as i64).min(until_next) as usize;
            let (block, rest) = out.split_at_mut(length);
            self.render_block(block);
            self.frame += length as i64;
            out = rest;
        }
    }

    fn render_block(&mut self, block: &mut [Frame]) {
        let mut left = [0.0; BLOCK_SIZE];
        let mut right = [0.0; BLOCK_SIZE];
        if self.frame >= self.resume_frame {
            self.synthesizer.render(&mut left[..block.len()], &mut right[..block.len()]);
        }
        for (out, (left, right)) in block.iter_mut().zip(left.into_iter().zip(right)) {
            *out = [left, right];
        }
        self.voices.retain_mut(|voice| {
            if voice.start > self.frame {
                return true;
            }
            let rest = &self.samples[&voice.sample][voice.position..];
            for (out, frame) in block.iter_mut().zip(rest) {
                out[0] += frame[0] * voice.gain[0];
                out[1] += frame[1] * voice.gain[1];
            }
            voice.position += block.len();
            block.len() < rest.len()
        });
        for frame in block {
            self.current_volume += (self.volume - self.current_volume).clamp(-VOLUME_SLOPE, VOLUME_SLOPE);
            *frame = frame.map(|sample| sample * self.current_volume);
        }
    }

    fn send(&mut self, channel: u4, message: MidiMessage) {
        let mut bytes = [0; 3];
        LiveEvent::Midi { channel, message }
            .write(&mut Cursor::new(&mut bytes))
            .expect("a channel message has at most three bytes");
        let [status, data1, data2] = bytes.map(i32::from);

        self.synthesizer.process_midi_message(status & 0x0f, status & 0xf0, data1, data2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMPULSE: SampleId = SampleId(1);
    const STEADY: SampleId = SampleId(2);
    const VOICE: VoiceId = VoiceId(0);
    const OTHER_VOICE: VoiceId = VoiceId(1);

    fn mixer() -> Mixer {
        let samples = HashMap::from([(IMPULSE, Box::from([[1.0; 2]])), (STEADY, Box::from([[0.25; 2]; 1000]))]);
        Mixer::new(samples, crate::synthesizer(crate::SOUNDFONT, 48000).unwrap(), 1.0, 0)
    }

    fn play(id: SampleId, voice: VoiceId) -> Action {
        Action::PlaySample { id, voice, gain: [1.0; 2] }
    }

    fn render(mixer: &mut Mixer, frames: usize, callback_size: usize) -> Vec<Frame> {
        let mut out = vec![[f32::NAN; 2]; frames];
        for buffer in out.chunks_mut(callback_size) {
            mixer.render(buffer);
        }
        out
    }

    #[test]
    fn scheduled_samples_start_at_their_exact_frame_for_any_callback_size() {
        let starts = [0, 1, 1000, 1001, 4863, 12345];
        for callback_size in [127, 256, 480, 1024] {
            let mut mixer = mixer();
            for start in starts {
                mixer.schedule(start, play(IMPULSE, VOICE));
            }

            let out = render(&mut mixer, 20000, callback_size);

            let heard: Vec<i64> = (0..).zip(&out).filter(|(_, frame)| **frame != [0.0; 2]).map(|(at, _)| at).collect();
            assert_eq!(heard, starts, "callback size {callback_size}");
            assert!(mixer.is_idle());
        }
    }

    #[test]
    fn requested_sample_starts_at_the_next_buffer_with_its_gain() {
        let mut mixer = mixer();
        mixer.set_volume(0.5);
        render(&mut mixer, 1024, 256);

        mixer.perform(Action::PlaySample {
            id: IMPULSE,
            voice: VOICE,
            gain: [1.0, 0.5],
        });

        assert_eq!(render(&mut mixer, 2, 256), [[0.5, 0.25], [0.0, 0.0]]);
    }

    #[test]
    fn volume_changes_without_a_jump() {
        let mut mixer = mixer();
        mixer.perform(play(STEADY, VOICE));
        render(&mut mixer, 100, 256);

        mixer.set_volume(0.8);

        let heard = render(&mut mixer, 500, 256);
        assert!(
            heard
                .windows(2)
                .all(|pair| (pair[0][0] - pair[1][0]).abs() <= 0.25 * VOLUME_SLOPE + f32::EPSILON)
        );
        assert!(heard[0][0] > 0.249);
        assert_eq!(heard[499], [0.25 * 0.8; 2]);
    }

    #[test]
    fn voice_played_again_cuts_its_previous_sound_only() {
        let mut mixer = mixer();
        mixer.schedule(0, play(STEADY, VOICE));
        mixer.schedule(600, play(STEADY, VOICE));
        mixer.schedule(1000, play(STEADY, OTHER_VOICE));

        let out = render(&mut mixer, 2000, 256);

        assert!(out[..1000].iter().all(|frame| *frame == [0.25; 2]));
        assert!(out[1000..1600].iter().all(|frame| *frame == [0.5; 2]));
        assert!(out[1600..].iter().all(|frame| *frame == [0.25; 2]));
    }

    #[test]
    fn reset_mixer_plays_only_what_is_scheduled_afterwards() {
        let mut mixer = mixer();
        mixer.schedule(0, play(STEADY, VOICE));
        mixer.schedule(600, play(STEADY, OTHER_VOICE));
        render(&mut mixer, 500, 256);

        mixer.reset(0);
        mixer.schedule(700, play(IMPULSE, VOICE));

        let out = render(&mut mixer, 1000, 256);
        assert_eq!(out.iter().position(|frame| *frame != [0.0; 2]), Some(700));
        assert!(mixer.is_idle());
    }

    #[test]
    fn midi_note_sounds_until_it_is_reset() {
        let mut mixer = mixer();
        mixer.perform(Action::PlayNote {
            channel: u4::default(),
            key: u7::from(60),
            velocity: u7::from(100),
            length: 48000,
        });
        assert!(render(&mut mixer, 4800, 256).iter().any(|frame| frame[0].abs() > 0.01));

        mixer.reset(0);

        assert!(render(&mut mixer, 4800, 256).iter().all(|frame| *frame == [0.0; 2]));
    }

    #[test]
    fn resumed_mixer_goes_on_where_it_was_paused_after_a_silence() {
        let play_all = |mixer: &mut Mixer| {
            mixer.schedule(0, play(STEADY, VOICE));
            mixer.schedule(1200, play(IMPULSE, OTHER_VOICE));
            mixer.perform(Action::PlayNote {
                channel: u4::default(),
                key: u7::from(60),
                velocity: u7::from(100),
                length: 1500,
            });
        };
        let mut undisturbed = mixer();
        play_all(&mut undisturbed);
        let expected = render(&mut undisturbed, 8000, 256);

        let mut mixer = mixer();
        play_all(&mut mixer);
        let before = render(&mut mixer, 512, 256);
        mixer.pause();
        let paused = render(&mut mixer, 1000, 256);
        mixer.resume(-300);
        let after = render(&mut mixer, 812 + 7488, 256);

        assert_eq!(before, expected[..512]);
        assert!(paused.iter().chain(&after[..812]).all(|frame| *frame == [0.0; 2]));
        assert_eq!(after[812..], expected[512..]);
    }

    #[test]
    fn cut_voice_falls_silent() {
        let mut mixer = mixer();
        mixer.perform(play(STEADY, VOICE));
        assert_eq!(render(&mut mixer, 1, 1), [[0.25; 2]]);

        mixer.perform(Action::CutVoice(VOICE));

        assert_eq!(render(&mut mixer, 1, 1), [[0.0; 2]]);
        assert!(mixer.is_idle());
    }
}
