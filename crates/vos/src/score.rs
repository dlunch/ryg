use ryg_chart::{Beat, BgmAction, BgmEvent, Note, Sound, u4, u7};
use zerocopy::little_endian::{I32, U32};

use crate::{Error, LANE_COUNT, text};

/// Resolution of note times and lengths, whatever the resolution of the embedded MIDI file is.
const TICKS_PER_BEAT: f64 = 768.0;

pub fn ticks_to_beat(ticks: impl Into<f64>) -> Beat {
    Beat(ticks.into() / TICKS_PER_BEAT)
}

/// Everything a container stores besides the MIDI file.
pub struct Score {
    pub title: String,
    pub artist: String,
    /// One below the displayed level.
    pub level: u8,
    pub parts: Vec<Part>,
    pub notes: Vec<Note>,
    pub background: Vec<BgmEvent>,
}

/// The instrument that a note array is meant for.
pub struct Part {
    pub channel: u4,
    pub program: u7,
    /// The first note.
    pub start: Beat,
}

/// The fields that note records of all containers have.
pub struct NoteEvent {
    pub time: I32,
    pub length: U32,
    pub channel: u8,
    pub key: u8,
    pub velocity: u8,
}

impl Score {
    /// `strings` are all the strings of the file that tell something about its encoding, starting with the title and the artist.
    pub fn new(strings: &[&[u8]; 4], level: u8) -> Self {
        let encoding = text::detect_encoding(strings);

        Self {
            title: text::decode(encoding, strings[0]).0,
            artist: text::decode(encoding, strings[1]).0,
            level,
            parts: Vec::new(),
            notes: Vec::new(),
            background: Vec::new(),
        }
    }

    /// `first` is the first note of the array.
    pub fn add_part(&mut self, instrument: U32, first: &NoteEvent) -> Result<(), Error> {
        // Drum arrays have an instrument above the program range, 0x80 or 0x8000_0000.
        let Some(program) = u8::try_from(instrument.get()).ok().and_then(u7::try_from) else {
            return Ok(());
        };
        self.parts.push(Part {
            channel: first.channel()?,
            program,
            start: first.beat(),
        });

        Ok(())
    }

    pub fn add_background(&mut self, note: &NoteEvent) -> Result<(), Error> {
        // Two known files have notes that lie minutes before the start of the song.
        if note.time.get() < 0 {
            return Ok(());
        }
        self.background.push(BgmEvent {
            beat: note.beat(),
            action: BgmAction::Play(note.sound()?),
        });

        Ok(())
    }

    pub fn add_note(&mut self, note: Note) -> Result<(), Error> {
        if note.lane >= LANE_COUNT {
            return Err(Error::InvalidLane(note.lane));
        }
        self.notes.push(note);

        Ok(())
    }
}

impl NoteEvent {
    pub fn to_playable(&self, lane: u8, hold: bool) -> Result<Note, Error> {
        Ok(Note {
            lane,
            beat: self.beat(),
            hold_end: hold.then(|| self.beat() + self.length()),
            sound: Some(self.sound()?),
        })
    }

    fn beat(&self) -> Beat {
        ticks_to_beat(self.time.get())
    }

    fn length(&self) -> Beat {
        ticks_to_beat(self.length.get())
    }

    fn channel(&self) -> Result<u4, Error> {
        u4::try_from(self.channel).ok_or(Error::InvalidChannel(self.channel))
    }

    fn sound(&self) -> Result<Sound, Error> {
        Ok(Sound::MidiNote {
            channel: self.channel()?,
            key: u7::try_from(self.key).ok_or(Error::InvalidKey(self.key))?,
            // Some authors went above the MIDI range to make a note louder.
            velocity: u7::try_from(self.velocity).unwrap_or(u7::max_value()),
            length: self.length(),
        })
    }
}
