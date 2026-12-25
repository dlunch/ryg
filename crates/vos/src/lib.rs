//! VOS / CANMusic charts: `.vos` files, which hold a MIDI file and the notes taken out of it.

mod can;
mod midi;
mod reader;
mod score;
mod segmented;
mod text;

use std::collections::HashMap;

use ryg_chart::{Beat, BgmAction, BgmEvent, Chart, Level, MidiMessage, Note, Timing, u4};
use ryg_vfs::{FilePath, Vfs};
use zerocopy::little_endian::U32;

use self::{midi::Midi, reader::Reader};

const LANE_COUNT: u8 = 7;
const DRUM_CHANNEL: u4 = u4::new(9);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unexpected end of data")]
    Truncated,
    #[error("unknown container version {0}")]
    UnknownContainer(u32),
    #[error("unknown container entry {0:?}")]
    UnknownEntry(String),
    #[error("the {0} is missing")]
    Missing(&'static str),
    #[error("unknown track file version {0:?}")]
    UnknownTrackVersion(String),
    #[error("invalid MIDI channel {0}")]
    InvalidChannel(u8),
    #[error("invalid MIDI key {0}")]
    InvalidKey(u8),
    #[error("invalid lane {0}")]
    InvalidLane(u8),
    #[error("lane assignment of note {note} in array {array}, which does not exist")]
    InvalidAssignment { array: u8, note: u32 },
    #[error("the embedded MIDI file has no MIDI header")]
    NotMidi,
    #[error("malformed event in the embedded MIDI file")]
    InvalidMidiEvent,
    #[error("the embedded MIDI file does not measure time in quarter notes")]
    UnsupportedMidiTiming,
    #[error("invalid tempo in the embedded MIDI file")]
    InvalidTempo,
    #[error("invalid time signature {0}/2^{1}")]
    InvalidTimeSignature(u8, u8),
    #[error(transparent)]
    File(#[from] ryg_vfs::Error),
}

/// Loads the chart at `path`.
pub fn load(files: &Vfs, path: &FilePath) -> Result<Chart, Error> {
    let data = files.read(path)?;
    let mut reader = Reader(&data);
    let (score, midi) = match reader.read::<U32>()?.get() {
        2 => can::parse(reader)?,
        3 => segmented::parse(&data, reader)?,
        version => return Err(Error::UnknownContainer(version)),
    };
    let midi = Midi::parse(midi)?;

    let mut candidates = score.notes;
    candidates.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));
    let mut notes: Vec<Note> = Vec::with_capacity(candidates.len());
    let mut background = score.background;
    // Start and end of the last note of each lane.
    let mut last: [Option<(Beat, Beat)>; LANE_COUNT as usize] = Default::default();
    for note in candidates {
        let lane = usize::from(note.lane);
        // Some files stack notes in a lane. The later one cannot be hit, but its sound belongs to the song.
        if last[lane].is_some_and(|(start, end)| note.beat == start || note.beat < end) {
            background.extend(note.sound.map(|sound| BgmEvent {
                beat: note.beat,
                action: BgmAction::Play(sound),
            }));
            continue;
        }
        last[lane] = Some((note.beat, note.hold_end.unwrap_or(note.beat)));
        notes.push(note);
    }
    let end = notes.iter().map(|note| note.beat.0).chain(background.iter().map(|event| event.beat.0));
    let bar_lines = midi.bar_lines(Beat(end.fold(0.0, f64::max)));

    // Channel state comes before the notes of the same beat, and the sort below keeps it there.
    let mut bgm = midi.messages;
    for part in score.parts {
        // The notes of an array normally play with the programs its MIDI track selects, some of which change during the song. An instrument that the
        // MIDI file never selects was given to the array in the editor, and is recorded nowhere else.
        let selected = bgm.iter().any(|event| {
            matches!(event.action, BgmAction::Midi { channel, message: MidiMessage::ProgramChange { program } }
                if channel == part.channel && program == part.program)
        });
        if part.channel != DRUM_CHANNEL && !selected {
            bgm.push(BgmEvent {
                beat: part.start,
                action: BgmAction::Midi {
                    channel: part.channel,
                    message: MidiMessage::ProgramChange { program: part.program },
                },
            });
        }
    }
    bgm.extend(background);
    bgm.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));

    let level = u16::from(score.level) + 1;

    Ok(Chart {
        title: score.title,
        artist: score.artist,
        name: format!("Level {level}"),
        level: Some(Level::Vos(level)),
        lane_count: LANE_COUNT,
        timing: Timing::new(midi::DEFAULT_BPM, &midi.tempos, &[]),
        notes,
        bgm,
        bar_lines,
        samples: HashMap::new(),
        background: None,
    })
}
