//! The `.pt` pattern file: a header, the instruments, and tracks of timed events. Everything after the header is encrypted.

use std::{collections::HashMap, iter};

use rand_mt::Mt;
use ryg_chart::Beat;
use zerocopy::{
    FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned, big_endian,
    little_endian::{F32, U16, U32},
};

use crate::{Error, name, take};

/// Older patterns have narrower structures and are not encrypted.
const CURRENT_VERSION: u16 = 0x100;
const BEATS_PER_MEASURE: f64 = 4.0;
/// Every measure becomes a bar line, so the number has to be bounded. Real patterns stay below 200.
const MAX_MEASURE: u32 = 9999;
/// Notes up to this long are taps, and nearly every tap is exactly this long.
const TAP_DURATION: Beat = Beat(0.125);

#[derive(FromBytes, IntoBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Header {
    signature: [u8; 4],
    version: big_endian::U16,
    ticks_per_measure: U16,
    tempo: F32,
    track_count: U16,
    ticks: U32,
    _seconds: F32,
    instrument_count: U16,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Instrument {
    index: U16,
    _streaming: u8,
    _garbage: u8,
    file_name: [u8; 64],
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct OldInstrument {
    index: u8,
    _streaming: u8,
    file_name: [u8; 64],
}

/// The current version has two more bytes after it.
#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct TrackHeader {
    signature: [u8; 4],
    _unknown: U16,
    _name: [u8; 64],
    _last_tick: U32,
    events_size: U32,
}

#[derive(Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct RawEvent {
    tick: U32,
    kind: u8,
    _garbage: [u8; 3],
    payload: [u8; 8],
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct OldEvent {
    tick: U32,
    kind: u8,
    payload: [u8; 6],
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct RawNote {
    instrument: U16,
    volume: Volume,
    pan: Pan,
    _attribute: u8,
    duration: U16,
    _reserved: u8,
}

const NOTE: u8 = 1;
const TRACK_VOLUME: u8 = 2;
const TEMPO: u8 = 3;
/// Always four beats at the start of the song.
const MEASURE_LENGTH: u8 = 4;

impl From<&OldEvent> for RawEvent {
    fn from(event: &OldEvent) -> Self {
        let [first, a, b, c, d, e] = event.payload;

        Self {
            tick: event.tick,
            kind: event.kind,
            _garbage: [0; 3],
            // The instrument of a note is a single byte in the old layout. The other fields are the same.
            payload: if event.kind == NOTE {
                [first, 0, a, b, c, d, e, 0]
            } else {
                [first, a, b, c, d, e, 0, 0]
            },
        }
    }
}

impl RawEvent {
    fn parse(&self, beat: impl Fn(u32) -> Beat) -> Result<Option<Event>, Error> {
        Ok(match self.kind {
            NOTE => {
                let note: &RawNote = zerocopy::transmute_ref!(&self.payload);
                let duration = note.duration.get().into();
                Some(Event::Note(Note {
                    instrument: note.instrument.get(),
                    volume: note.volume,
                    pan: note.pan,
                    hold_end: (beat(duration) > TAP_DURATION).then(|| beat(self.tick.get().saturating_add(duration))),
                }))
            }
            TRACK_VOLUME => Some(Event::TrackVolume(Volume(self.payload[0]))),
            TEMPO => {
                let [a, b, c, d, ..] = self.payload;
                Some(Event::Tempo(tempo(F32::from_bytes([a, b, c, d]))?))
            }
            MEASURE_LENGTH => None,
            kind => return Err(Error::UnknownEvent(kind)),
        })
    }
}

/// From 0 to 127.
#[derive(Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(transparent)]
pub struct Volume(u8);

impl Volume {
    pub const FULL: Self = Self(127);

    /// Linear gain of a note on a track with volume `track`. The product of the two volumes is linear in decibels, from -50 to 0.
    pub fn gain(self, track: Self) -> f32 {
        let level = f32::from(self.0) / 127.0 * f32::from(track.0) / 127.0;

        10f32.powf((level - 1.0) * 50.0 / 20.0).min(1.0)
    }
}

/// From 0, left, to 127, right.
#[derive(Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(transparent)]
pub struct Pan(u8);

impl Pan {
    /// The game attenuates the channel on the other side by up to 100 dB, linearly in decibels. The result does the same to that channel when the
    /// distance from the center is taken off its linear gain.
    pub fn position(self) -> f32 {
        let decibels = f32::from(self.0) * 200.0 / 127.0 - 100.0;

        (1.0 - 10f32.powf(-decibels.abs() / 20.0)).copysign(decibels)
    }
}

pub enum Event {
    Note(Note),
    /// Applies to the notes of the track from here on.
    TrackVolume(Volume),
    Tempo(f64),
}

pub struct Note {
    pub instrument: u16,
    pub volume: Volume,
    pub pan: Pan,
    /// Where a hold ends; `None` for a tap.
    pub hold_end: Option<Beat>,
}

pub struct Pattern {
    pub tempo: f64,
    pub bar_lines: Vec<Beat>,
    /// File names by the index notes refer to.
    pub instruments: HashMap<u16, String>,
    /// Events of each track in order.
    pub tracks: Vec<Vec<(Beat, Event)>>,
}

impl Pattern {
    pub fn first_note_of(&self, instrument: u16) -> Option<Beat> {
        let notes = self
            .tracks
            .iter()
            .flatten()
            .filter(|(_, event)| matches!(event, Event::Note(note) if note.instrument == instrument));

        notes.map(|(beat, _)| *beat).min_by(|a, b| a.0.total_cmp(&b.0))
    }

    pub fn parse(file: &[u8]) -> Result<Self, Error> {
        let (header, body) = Header::ref_from_prefix(file).map_err(|_| Error::Truncated)?;
        if header.signature != *b"PTFF" {
            return Err(Error::NotPattern);
        }
        let version = header.version.get();
        if version > CURRENT_VERSION {
            return Err(Error::UnknownVersion(version));
        }
        let is_old = version < CURRENT_VERSION;
        let ticks_per_measure = header.ticks_per_measure.get();
        let ticks = header.ticks.get();
        let last_measure = ticks
            .checked_div(ticks_per_measure.into())
            .filter(|measure| *measure <= MAX_MEASURE)
            .ok_or(Error::InvalidLength { ticks, ticks_per_measure })?;
        let beat = |tick: u32| Beat(f64::from(tick) * BEATS_PER_MEASURE / f64::from(ticks_per_measure));

        let mut body = body.to_vec();
        if !is_old {
            decrypt(header, &mut body);
        }
        let mut rest = body.as_slice();

        let mut instruments = HashMap::new();
        for _ in 0..header.instrument_count.get() {
            let (index, file_name) = if is_old {
                let instrument: &OldInstrument = take(&mut rest)?;
                (instrument.index.into(), &instrument.file_name)
            } else {
                let instrument: &Instrument = take(&mut rest)?;
                (instrument.index.get(), &instrument.file_name)
            };
            instruments.insert(index, name(file_name));
        }

        let mut tracks = Vec::new();
        for _ in 0..header.track_count.get() {
            let track: &TrackHeader = take(&mut rest)?;
            if track.signature != *b"EZTR" {
                return Err(Error::NotPattern);
            }
            if !is_old {
                take::<U16>(&mut rest)?;
            }
            let (events, next) = rest.split_at_checked(track.events_size.get() as usize).ok_or(Error::Truncated)?;
            rest = next;

            let mut events = if is_old {
                let events = <[OldEvent]>::ref_from_bytes(events).map_err(|_| Error::Truncated)?;
                events.iter().map(RawEvent::from).collect()
            } else {
                <[RawEvent]>::ref_from_bytes(events).map_err(|_| Error::Truncated)?.to_vec()
            };
            events.sort_by_key(|event| event.tick.get());

            let mut parsed = Vec::with_capacity(events.len());
            for event in &events {
                if let Some(action) = event.parse(beat)? {
                    parsed.push((beat(event.tick.get()), action));
                }
            }
            tracks.push(parsed);
        }

        Ok(Self {
            tempo: tempo(header.tempo)?,
            bar_lines: (0..=last_measure).map(|measure| Beat(f64::from(measure) * BEATS_PER_MEASURE)).collect(),
            instruments,
            tracks,
        })
    }
}

fn tempo(value: F32) -> Result<f64, Error> {
    let tempo = value.get();
    if !(tempo.is_finite() && tempo > 0.0) {
        return Err(Error::InvalidTempo(tempo));
    }

    Ok(tempo.into())
}

/// Each eight-byte block is XORed with two Mersenne Twister outputs and with a chaining value: the previous one encrypted with TEA, using the
/// previous plain block as both halves of the key.
fn decrypt(header: &Header, data: &mut [u8]) {
    let header = header.as_bytes();
    let mut pad = Mt::new_with_key(header.as_chunks().0.iter().map(|word| u32::from_le_bytes(*word)));
    let mut chain = [header.iter().map(|byte| u32::from(*byte)).sum(), crc32fast::hash(header)];

    for block in data.chunks_mut(8) {
        let mask = chain.map(|word| U32::new(word ^ pad.next_u32()));
        iter::zip(&mut *block, mask.as_bytes()).for_each(|(byte, mask)| *byte ^= mask);
        if let Ok(plain) = <[U32; 2]>::ref_from_bytes(block) {
            chain = encrypt_tea(chain, plain.map(U32::get));
        }
    }
}

fn encrypt_tea([mut a, mut b]: [u32; 2], [even_key, odd_key]: [u32; 2]) -> [u32; 2] {
    let mix = |word: u32, sum: u32| (word << 4).wrapping_add(even_key) ^ word.wrapping_add(sum) ^ (word >> 5).wrapping_add(odd_key);
    let mut sum = 0u32;
    for _ in 0..32 {
        sum = sum.wrapping_add(0x9e37_79b9);
        a = a.wrapping_add(mix(b, sum));
        b = b.wrapping_add(mix(a, sum));
    }

    [a, b]
}
