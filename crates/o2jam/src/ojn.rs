//! The `.ojn` note file: a header and, for each difficulty, a list of blocks that divide one measure of one channel into equal cells.

use std::{collections::HashMap, iter, mem::size_of, ops::RangeInclusive};

use encoding_rs::Encoding;
use ryg_chart::{Beat, BgmAction, BgmEvent, Chart, ChartInfo, Level, Note, Sound, Timing, VoiceId};
use zerocopy::{
    FromBytes, Immutable, KnownLayout, Unaligned,
    little_endian::{F32, U16, U32},
};

use crate::{
    Error,
    ojm::{Bank, Samples},
    text::detect_encoding,
};

/// The charts of a file, in their order in it.
#[derive(Clone, Copy, Debug)]
pub enum Difficulty {
    Easy,
    Normal,
    Hard,
}

impl Difficulty {
    pub const ALL: [Self; 3] = [Self::Easy, Self::Normal, Self::Hard];
}

const MEASURE_LENGTH_CHANNEL: u16 = 0;
const TEMPO_CHANNEL: u16 = 1;
const LANE_CHANNELS: RangeInclusive<u16> = 2..=8;
const LANE_COUNT: u8 = 7;

/// Every measure up to the last one becomes a bar line, so the number has to be bounded. Real charts stay in the hundreds.
const MAX_MEASURE: u32 = 9999;
const FULL_MEASURE: Beat = Beat(4.0);

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Header {
    _song_id: U32,
    signature: [u8; 4],
    _encoder_version: F32,
    _genre: U32,
    tempo: F32,
    levels: [U16; 3],
    _unused_level: U16,
    _event_counts: [U32; 3],
    /// These count a hold twice, for its start and its end.
    _note_counts: [U32; 3],
    _measure_counts: [U32; 3],
    block_counts: [U32; 3],
    _old_encoder_version: U16,
    _old_song_id: U16,
    _old_genre: [u8; 20],
    _thumbnail_size: U32,
    _file_version: U32,
    title: [u8; 64],
    artist: [u8; 32],
    charter: [u8; 32],
    sound_file: [u8; 32],
    cover_size: U32,
    _durations: [U32; 3],
    block_offsets: [U32; 3],
    cover_offset: U32,
}

pub const HEADER_SIZE: usize = size_of::<Header>();

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct BlockHeader {
    measure: U32,
    channel: U16,
    cell_count: U16,
}

struct Block<'a> {
    measure: usize,
    cells: Cells<'a>,
}

enum Cells<'a> {
    /// Length of the measure relative to a full one. It cuts the measure short without affecting the positions in it. Zero is an empty cell.
    MeasureLength(&'a [F32]),
    /// Zero is an empty cell.
    Tempo(&'a [F32]),
    Lane(u8, &'a [NoteCell]),
    Background(&'a [NoteCell]),
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct NoteCell {
    /// One more than the sample index; zero is an empty cell.
    reference: U16,
    volume_pan: VolumePan,
    kind: NoteKind,
}

/// Volume in the upper four bits and pan in the lower ones, zero being the default of each.
#[derive(Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(transparent)]
struct VolumePan(u8);

impl VolumePan {
    fn volume(self) -> f32 {
        match self.0 >> 4 {
            0 => 1.0,
            volume => f32::from(volume) / 16.0,
        }
    }

    fn pan(self) -> f32 {
        match self.0 & 0xf {
            0 => 0.0,
            pan => (f32::from(pan) - 8.0) / 8.0,
        }
    }
}

/// The lower two bits are the shape of the note and the third one selects the sample bank.
#[derive(Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(transparent)]
struct NoteKind(u8);

impl NoteKind {
    fn shape(self) -> NoteShape {
        match self.0 & 0b11 {
            2 => NoteShape::HoldStart,
            3 => NoteShape::HoldEnd,
            _ => NoteShape::Tap,
        }
    }

    fn bank(self) -> Bank {
        if self.0 & 0b100 == 0 { Bank::Key } else { Bank::Background }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum NoteShape {
    Tap,
    HoldStart,
    HoldEnd,
}

struct LaneEvent {
    beat: Beat,
    shape: NoteShape,
    sound: Option<Sound>,
}

pub struct Song<'a> {
    file: &'a [u8],
    header: &'a Header,
    encoding: &'static Encoding,
}

impl<'a> Song<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Self, Error> {
        let (header, _) = Header::ref_from_prefix(file).map_err(|_| Error::Truncated("OJN"))?;
        if header.signature != *b"ojn\0" {
            return Err(Error::NotOjn);
        }
        let encoding = detect_encoding(&[until_nul(&header.title), until_nul(&header.artist), until_nul(&header.charter)].join(&b'\n'));

        Ok(Self { file, header, encoding })
    }

    pub fn sound_file(&self) -> String {
        self.text(&self.header.sound_file)
    }

    /// A JPEG file, empty if there is none.
    pub fn cover(&self) -> Result<&'a [u8], Error> {
        let start = self.header.cover_offset.get() as usize;
        let cover = self.file.get(start..).and_then(|rest| rest.get(..self.header.cover_size.get() as usize));

        cover.ok_or(Error::Truncated("OJN"))
    }

    /// Describes `chart` by the header alone.
    pub fn info(&self, difficulty: Difficulty) -> Result<ChartInfo, Error> {
        Ok(ChartInfo {
            title: self.text(&self.header.title),
            artist: self.text(&self.header.artist),
            name: self.name(difficulty),
            level: Some(self.level(difficulty)),
            lane_count: LANE_COUNT,
            note_count: None,
            bpm: tempo(self.header.tempo)?,
        })
    }

    fn name(&self, difficulty: Difficulty) -> String {
        format!("{difficulty:?} {}", self.header.levels[difficulty as usize])
    }

    fn level(&self, difficulty: Difficulty) -> Level {
        Level::O2jam(self.header.levels[difficulty as usize].get())
    }

    fn text(&self, field: &[u8]) -> String {
        self.encoding.decode_without_bom_handling(until_nul(field)).0.into_owned()
    }

    fn blocks(&self, difficulty: Difficulty) -> Result<Vec<Block<'a>>, Error> {
        let offset = self.header.block_offsets[difficulty as usize].get() as usize;
        let count = self.header.block_counts[difficulty as usize];
        let mut rest = self.file.get(offset..).ok_or(Error::Truncated("OJN"))?;

        (0..count.get())
            .map(|_| {
                let (header, body) = BlockHeader::ref_from_prefix(rest).map_err(|_| Error::Truncated("OJN"))?;
                rest = body;
                let measure = header.measure.get();
                if measure > MAX_MEASURE {
                    return Err(Error::InvalidMeasure(measure));
                }
                let count = header.cell_count.get().into();
                let cells = match header.channel.get() {
                    MEASURE_LENGTH_CHANNEL => Cells::MeasureLength(take_cells(&mut rest, count)?),
                    TEMPO_CHANNEL => Cells::Tempo(take_cells(&mut rest, count)?),
                    channel if LANE_CHANNELS.contains(&channel) => {
                        Cells::Lane((channel - LANE_CHANNELS.start()) as u8, take_cells(&mut rest, count)?)
                    }
                    _ => Cells::Background(take_cells(&mut rest, count)?),
                };

                Ok(Block {
                    measure: measure as usize,
                    cells,
                })
            })
            .collect()
    }

    pub fn chart(&self, difficulty: Difficulty, samples: Samples) -> Result<Chart, Error> {
        let blocks = self.blocks(difficulty)?;
        let bar_lines = bar_lines(&blocks)?;
        let positions = |block: &Block, count: usize| {
            let start = bar_lines[block.measure];
            (0..count).map(move |index| start + Beat(FULL_MEASURE.0 * index as f64 / count as f64))
        };
        let sound = |cell: &NoteCell, index: u16| {
            let id = cell.kind.bank().sample_id(index);
            samples.contains_key(&id).then(|| Sound::Sample {
                id,
                voice: VoiceId(id.0),
                volume: cell.volume_pan.volume(),
                pan: cell.volume_pan.pan(),
            })
        };

        let mut tempo_changes = Vec::new();
        let mut lanes: [Vec<LaneEvent>; LANE_COUNT as usize] = Default::default();
        let mut bgm = Vec::new();
        for block in blocks {
            match block.cells {
                Cells::MeasureLength(_) => {}
                Cells::Tempo(cells) => {
                    for (beat, cell) in iter::zip(positions(&block, cells.len()), cells) {
                        if cell.get() != 0.0 {
                            tempo_changes.push((beat, tempo(*cell)?));
                        }
                    }
                }
                Cells::Lane(lane, cells) => {
                    for (beat, cell) in iter::zip(positions(&block, cells.len()), cells) {
                        if let Some(index) = cell.reference.get().checked_sub(1) {
                            lanes[usize::from(lane)].push(LaneEvent {
                                beat,
                                shape: cell.kind.shape(),
                                sound: sound(cell, index),
                            });
                        }
                    }
                }
                Cells::Background(cells) => {
                    for (beat, cell) in iter::zip(positions(&block, cells.len()), cells) {
                        // A hold in the background repeats its reference at the end, where the sound must not start again.
                        if let Some(index) = cell.reference.get().checked_sub(1)
                            && cell.kind.shape() != NoteShape::HoldEnd
                            && let Some(sound) = sound(cell, index)
                        {
                            bgm.push(BgmEvent {
                                beat,
                                action: BgmAction::Play(sound),
                            });
                        }
                    }
                }
            }
        }

        let mut notes = Vec::new();
        for (lane, mut events) in iter::zip(0.., lanes) {
            events.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));
            place_lane(lane, &events, &mut notes, &mut bgm);
        }
        notes.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));
        bgm.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));

        Ok(Chart {
            title: self.text(&self.header.title),
            artist: self.text(&self.header.artist),
            name: self.name(difficulty),
            level: Some(self.level(difficulty)),
            lane_count: LANE_COUNT,
            timing: Timing::new(tempo(self.header.tempo)?, &tempo_changes, &[]),
            notes,
            bgm,
            bar_lines,
            samples,
            background: None,
        })
    }
}

/// Start of every measure up to the last one used, indexed by measure number.
fn bar_lines(blocks: &[Block]) -> Result<Vec<Beat>, Error> {
    let mut lengths = HashMap::new();
    for block in blocks {
        let Cells::MeasureLength(cells) = block.cells else { continue };
        for length in cells.iter().map(|cell| cell.get()).filter(|length| *length != 0.0) {
            if !(length.is_finite() && length > 0.0) {
                return Err(Error::InvalidMeasureLength(length));
            }
            lengths.insert(block.measure, Beat(FULL_MEASURE.0 * f64::from(length)));
        }
    }

    let last_measure = blocks.iter().map(|block| block.measure).max().unwrap_or(0);
    let mut start = Beat(0.0);

    Ok((0..=last_measure)
        .map(|measure| {
            let bar_line = start;
            start = start + lengths.get(&measure).copied().unwrap_or(FULL_MEASURE);
            bar_line
        })
        .collect())
}

/// Turns the events of a lane, in order, into notes. Charts in circulation have holds without an end, ends without a start and taps inside holds:
/// a hold start that is not followed by an end before the next start is a tap, a stray end is ignored, and a tap that cannot be hit because its
/// lane is held plays by itself.
fn place_lane(lane: u8, events: &[LaneEvent], notes: &mut Vec<Note>, bgm: &mut Vec<BgmEvent>) {
    let mut held = false;
    for (index, event) in events.iter().enumerate() {
        let hold_end = match event.shape {
            NoteShape::HoldEnd => {
                held = false;
                continue;
            }
            NoteShape::Tap if held => {
                bgm.extend(event.sound.map(|sound| BgmEvent {
                    beat: event.beat,
                    action: BgmAction::Play(sound),
                }));
                continue;
            }
            NoteShape::Tap => None,
            NoteShape::HoldStart => {
                let next = events[index + 1..].iter().find(|next| next.shape != NoteShape::Tap);
                next.filter(|next| next.shape == NoteShape::HoldEnd).map(|end| end.beat)
            }
        };
        held |= hold_end.is_some();
        notes.push(Note {
            lane,
            beat: event.beat,
            hold_end,
            sound: event.sound,
        });
    }
}

fn tempo(cell: F32) -> Result<f64, Error> {
    let tempo = cell.get();
    if !(tempo.is_finite() && tempo > 0.0) {
        return Err(Error::InvalidTempo(tempo));
    }

    Ok(tempo.into())
}

fn take_cells<'a, T: FromBytes + KnownLayout + Immutable + Unaligned>(rest: &mut &'a [u8], count: usize) -> Result<&'a [T], Error> {
    let (cells, next) = <[T]>::ref_from_prefix_with_elems(rest, count).map_err(|_| Error::Truncated("OJN"))?;
    *rest = next;

    Ok(cells)
}

fn until_nul(field: &[u8]) -> &[u8] {
    field.split(|byte| *byte == 0).next().unwrap_or_default()
}
