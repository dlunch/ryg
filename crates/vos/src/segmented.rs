//! Container version 3 (VOS): a table of segments. The `inf` segment has the song information and the notes.

use zerocopy::{
    FromBytes, Immutable, KnownLayout, Unaligned,
    little_endian::{I32, U16, U32},
};

use crate::{
    Error,
    reader::Reader,
    score::{NoteEvent, Score},
};

const EDITOR_SIGNATURE: &[u8] = b"VOS1";

/// A segment ends where the next one in the table starts. The last one is named `EOF`.
#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Segment {
    offset: U32,
    /// Padded with zeros.
    name: [u8; 16],
}

/// Precedes the song information in some files, and is followed by one string.
#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct EditorHeader {
    _signature: [u8; 4],
    _version: U16,
    _reserved: [u8; 64],
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct SongInfo {
    _song_type: u8,
    _extended_type: u8,
    /// In milliseconds.
    _length: U32,
    level: u8,
    _reserved: [u8; 1023],
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct ArrayHeader {
    instrument: U32,
    note_count: U32,
    _reserved: [u8; 14],
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct NoteRecord {
    time: I32,
    length: U32,
    /// Status byte of a MIDI note-on message, or 0 in an unused record.
    status: u8,
    key: u8,
    velocity: u8,
    assignment: Assignment,
    hold: u8,
}

/// From the lowest bit: 4 bits for the index of the array the note comes from, 3 bits for the lane, 1 bit for whether the player plays it.
#[derive(Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(transparent)]
struct Assignment(u8);

impl Assignment {
    fn is_playable(self) -> bool {
        self.0 & 0x80 != 0
    }

    fn lane(self) -> u8 {
        self.0 >> 4 & 0x7
    }
}

impl From<&NoteRecord> for NoteEvent {
    fn from(record: &NoteRecord) -> Self {
        Self {
            time: record.time,
            length: record.length,
            channel: record.status & 0xf,
            key: record.key,
            velocity: record.velocity,
        }
    }
}

/// Returns the notes and the embedded MIDI file. `table` is the part of `data` that starts with the segment table.
pub fn parse<'a>(data: &'a [u8], mut table: Reader<'a>) -> Result<(Score, &'a [u8]), Error> {
    let (mut info, mut midi) = (None, None);
    let mut segment = table.read::<Segment>()?;
    loop {
        let name = segment.name.split(|byte| *byte == 0).next().unwrap_or_default();
        let content = match name {
            b"inf" => &mut info,
            b"mid" => &mut midi,
            b"EOF" => break,
            _ => return Err(Error::UnknownEntry(name.escape_ascii().to_string())),
        };
        let next = table.read::<Segment>()?;
        *content = Some(
            data.get(segment.offset.get() as usize..next.offset.get() as usize)
                .ok_or(Error::Truncated)?,
        );
        segment = next;
    }

    Ok((
        parse_info(Reader(info.ok_or(Error::Missing("inf segment"))?))?,
        midi.ok_or(Error::Missing("mid segment"))?,
    ))
}

fn parse_info(mut info: Reader) -> Result<Score, Error> {
    if info.0.starts_with(EDITOR_SIGNATURE) {
        info.read::<EditorHeader>()?;
        read_string(&mut info)?;
    }
    // Title, artist, genre and author.
    let strings = [
        read_string(&mut info)?,
        read_string(&mut info)?,
        read_string(&mut info)?,
        read_string(&mut info)?,
    ];
    let mut score = Score::new(&strings, info.read::<SongInfo>()?.level);

    let mut arrays = Vec::new();
    while !info.0.is_empty() {
        let header = info.read::<ArrayHeader>()?;
        arrays.push((header.instrument, info.read_slice::<NoteRecord>(header.note_count.get())?));
    }
    // The last array repeats the notes of the others that the player plays. Its copies are the ones to use: where they differ from the originals, it
    // is because their lane, length or hold flag was corrected.
    let (_, playable) = arrays.pop().ok_or(Error::Missing("array of playable notes"))?;

    for (instrument, records) in arrays {
        let mut records = records.iter().filter(|record| record.status != 0).peekable();
        if let Some(first) = records.peek() {
            score.add_part(instrument, &NoteEvent::from(*first))?;
        }
        for record in records.filter(|record| !record.assignment.is_playable()) {
            score.add_background(&record.into())?;
        }
    }
    for record in playable.iter().filter(|record| record.status != 0) {
        score.add_note(NoteEvent::from(record).to_playable(record.assignment.lane(), record.hold != 0)?)?;
    }

    Ok(score)
}

fn read_string<'a>(reader: &mut Reader<'a>) -> Result<&'a [u8], Error> {
    let length = *reader.read::<u8>()?;

    reader.read_slice(length.into())
}
