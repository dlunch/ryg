//! Format-independent chart model: every format parser produces it and the player consumes it.

mod timing;

use std::{collections::HashMap, fmt, sync::Arc};

pub use midly::{
    MidiMessage,
    num::{u4, u7},
};
use ryg_animation::Animation;

pub use self::timing::{Beat, Timing};

#[derive(Clone)]
pub struct Chart {
    pub title: String,
    pub artist: String,
    /// Distinguishes this chart from the others of the song, e.g. a difficulty name.
    pub name: String,
    /// `None` if its file does not tell.
    pub level: Option<Level>,
    /// Number of playable lanes; `Note::lane` is below this.
    pub lane_count: u8,
    pub timing: Timing,
    /// Sorted by `beat`. Notes of a lane do not overlap.
    pub notes: Vec<Note>,
    /// Sorted by `beat`.
    pub bgm: Vec<BgmEvent>,
    /// Measure boundaries, sorted.
    pub bar_lines: Vec<Beat>,
    /// Audio file contents (wav, ogg, mp3, ...) by id; the container is detected from the bytes.
    pub samples: HashMap<SampleId, Arc<[u8]>>,
    /// Runs along the song, from beat 0 on. Its time is that of the song.
    pub background: Option<Arc<Animation>>,
}

/// How hard a chart is for its maker. Each format has a scale of its own, so levels sort by format first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Mostly from 1 to 12.
    Bms(u32),
    /// Up to about 200.
    O2jam(u16),
    /// From 1 to 10.
    Vos(u16),
}

/// What is shown of a chart before it is played.
#[derive(Clone)]
pub struct ChartInfo {
    pub title: String,
    pub artist: String,
    /// `Chart::name`
    pub name: String,
    /// `Chart::level`
    pub level: Option<Level>,
    pub lane_count: u8,
    /// `None` if only reading the whole chart would tell.
    pub note_count: Option<usize>,
    /// Tempo at the start, or the one a format declares for the song.
    pub bpm: f64,
}

impl Chart {
    pub fn info(&self) -> ChartInfo {
        ChartInfo {
            title: self.title.clone(),
            artist: self.artist.clone(),
            name: self.name.clone(),
            level: self.level,
            lane_count: self.lane_count,
            note_count: Some(self.notes.len()),
            bpm: self.timing.initial_bpm(),
        }
    }
}

impl fmt::Display for ChartInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.artist.is_empty() {
            write!(f, "{} - ", self.artist)?;
        }
        write!(f, "{} [{}]", self.title, self.name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SampleId(pub u32);

/// Playing a voice again cuts off what is left of its previous sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceId(pub u32);

/// A note the player has to hit.
#[derive(Clone)]
pub struct Note {
    pub lane: u8,
    pub beat: Beat,
    /// Where a hold note is released; `None` for a tap.
    pub hold_end: Option<Beat>,
    /// Played when the note is hit.
    pub sound: Option<Sound>,
}

/// Something that happens by itself when the song reaches `beat`.
#[derive(Clone)]
pub struct BgmEvent {
    pub beat: Beat,
    pub action: BgmAction,
}

#[derive(Clone)]
pub enum BgmAction {
    Play(Sound),
    /// Channel state change (program, controller, pitch bend, ...) for the MIDI synthesizer.
    Midi {
        channel: u4,
        message: MidiMessage,
    },
}

#[derive(Clone, Copy)]
pub enum Sound {
    Sample {
        id: SampleId,
        voice: VoiceId,
        /// Linear gain, 0.0 to 1.0.
        volume: f32,
        /// -1.0 is left, 1.0 is right.
        pan: f32,
    },
    /// A MIDI note-on followed by its note-off `length` later.
    MidiNote { channel: u4, key: u7, velocity: u7, length: Beat },
}
