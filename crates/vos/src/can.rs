//! Container version 2 (CANMusic): a list of files. The `.trk` file has the song information and the notes.

use ryg_chart::Note;
use zerocopy::{
    FromBytes, Immutable, KnownLayout, Unaligned,
    little_endian::{I32, U16, U32},
};

use crate::{
    Error,
    reader::Reader,
    score::{NoteEvent, Score, ticks_to_beat},
};

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct SongInfo {
    _unknown: [u8; 11],
    /// In the unit of note times.
    _length_ticks: U32,
    /// In milliseconds.
    _length: U32,
    _reserved: [u8; 1024],
    array_count: U32,
    _unknown_count: U32,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct ArrayInfo {
    _unknown: u8,
    instrument: U32,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct PlayInfo {
    _unknown: u8,
    level: u8,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct NoteRecord {
    _reserved: u8,
    time: I32,
    key: u8,
    channel: u8,
    velocity: u8,
    /// Set for exactly the notes that have a `LaneAssignment`.
    _playable: u8,
    _unknown: u8,
    hold: u8,
    length: U32,
    _background: u8,
}

/// A note without a MIDI key. Whatever it sounds like is not in the file.
#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct SilentNoteRecord {
    time: I32,
    _unknown: [u8; 2],
    _lane: u8,
    _playable: u8,
}

/// Gives a note to the player.
#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct LaneAssignment {
    /// The number of arrays stands for the list of `SilentNoteRecord`s.
    array: u8,
    note: U32,
    lane: u8,
}

impl From<&NoteRecord> for NoteEvent {
    fn from(record: &NoteRecord) -> Self {
        Self {
            time: record.time,
            length: record.length,
            channel: record.channel,
            key: record.key,
            velocity: record.velocity,
        }
    }
}

/// Returns the notes and the embedded MIDI file. `files` starts with the first file.
pub fn parse<'a>(mut files: Reader<'a>) -> Result<(Score, &'a [u8]), Error> {
    let (mut track, mut midi) = (None, None);
    while !files.0.is_empty() {
        let name_length = files.read::<U32>()?.get();
        let name = files.read_slice::<u8>(name_length)?;
        let content = match name {
            b"Vosctemp.trk" => &mut track,
            b"VOSCTEMP.mid" => &mut midi,
            _ => return Err(Error::UnknownEntry(name.escape_ascii().to_string())),
        };
        let length = files.read::<U32>()?.get();
        *content = Some(files.read_slice::<u8>(length)?);
    }

    Ok((
        parse_track(Reader(track.ok_or(Error::Missing("track file"))?))?,
        midi.ok_or(Error::Missing("MIDI file"))?,
    ))
}

fn parse_track(mut track: Reader) -> Result<Score, Error> {
    let version = track.read::<[u8; 6]>()?;
    let has_silent_notes = match version {
        b"VOS006" => false,
        b"VOS008" | b"VOS009" | b"VOS022" => true,
        _ => return Err(Error::UnknownTrackVersion(version.escape_ascii().to_string())),
    };
    // Title, artist, composer and author.
    let strings = [
        read_string(&mut track)?,
        read_string(&mut track)?,
        read_string(&mut track)?,
        read_string(&mut track)?,
    ];
    let _genre = read_string(&mut track)?;
    let info = track.read::<SongInfo>()?;
    let array_infos = track.read_slice::<ArrayInfo>(info.array_count.get())?;
    let mut score = Score::new(&strings, track.read::<PlayInfo>()?.level);
    let _mode_name = read_string(&mut track)?;
    track.read::<U32>()?;

    let mut arrays = Vec::with_capacity(array_infos.len());
    for array_info in array_infos {
        let note_count = track.read::<U32>()?.get();
        let records = track.read_slice::<NoteRecord>(note_count)?;
        if let Some(first) = records.first() {
            score.add_part(array_info.instrument, &first.into())?;
        }
        arrays.push(records.iter().map(Some).collect::<Vec<_>>());
    }

    let silent_note_count = if has_silent_notes { track.read::<U32>()?.get() } else { 0 };
    let silent_notes = track.read_slice::<SilentNoteRecord>(silent_note_count)?;
    let assignment_count = track.read::<U32>()?.get();
    // Groups of playable notes and lyrics follow. Neither affects how the song plays.
    for assignment in track.read_slice::<LaneAssignment>(assignment_count)? {
        let array = usize::from(assignment.array);
        let index = assignment.note.get() as usize;
        let invalid = Error::InvalidAssignment {
            array: assignment.array,
            note: assignment.note.get(),
        };
        if array == arrays.len() {
            score.add_note(Note {
                lane: assignment.lane,
                beat: ticks_to_beat(silent_notes.get(index).ok_or(invalid)?.time.get()),
                hold_end: None,
                sound: None,
            })?;
            continue;
        }
        // A note can be assigned twice, which has no effect.
        if let Some(record) = arrays.get_mut(array).and_then(|records| records.get_mut(index)).ok_or(invalid)?.take() {
            score.add_note(NoteEvent::from(record).to_playable(assignment.lane, record.hold != 0)?)?;
        }
    }
    for record in arrays.into_iter().flatten().flatten() {
        score.add_background(&record.into())?;
    }

    Ok(score)
}

fn read_string<'a>(reader: &mut Reader<'a>) -> Result<&'a [u8], Error> {
    let length = reader.read::<U16>()?.get();

    reader.read_slice(length.into())
}
