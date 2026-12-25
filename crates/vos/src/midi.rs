use midly::{EventIter, MetaMessage, TrackEventKind};
use ryg_chart::{Beat, BgmAction, BgmEvent, MidiMessage};
use zerocopy::{
    FromBytes, Immutable, KnownLayout, Unaligned,
    big_endian::{I16, U16, U32},
};

use crate::{Error, reader::Reader};

pub const DEFAULT_BPM: f64 = 120.0;
const MAX_DATA_BYTE: u8 = 0x7f;
const DEFAULT_MEASURE: Beat = Beat(4.0);
/// MIDI expresses note values in thirty-second notes at the finest.
const MAX_DENOMINATOR_EXPONENT: u8 = 5;

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct ChunkHeader {
    id: [u8; 4],
    length: U32,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct FileHeader {
    chunk: ChunkHeader,
    _format: U16,
    track_count: U16,
    /// Ticks per quarter note, or a time code format if the highest bit is set.
    division: I16,
}

pub struct Midi {
    pub messages: Vec<BgmEvent>,
    /// In beats per minute.
    pub tempos: Vec<(Beat, f64)>,
    /// Measure lengths from a position on, sorted.
    measures: Vec<(Beat, Beat)>,
}

impl Midi {
    pub fn parse(data: &[u8]) -> Result<Self, Error> {
        let mut chunks = Reader(data);
        let header = chunks.read::<FileHeader>()?;
        if header.chunk.id != *b"MThd" {
            return Err(Error::NotMidi);
        }
        let ticks_per_beat = header.division.get();
        if ticks_per_beat <= 0 {
            return Err(Error::UnsupportedMidiTiming);
        }

        let mut midi = Self {
            messages: Vec::new(),
            tempos: Vec::new(),
            measures: Vec::new(),
        };
        for _ in 0..header.track_count.get() {
            let chunk = chunks.read::<ChunkHeader>()?;
            let content = chunks.read_slice(chunk.length.get())?;
            if chunk.id == *b"MTrk" {
                midi.add_track(content.to_vec(), ticks_per_beat.into())?;
            }
        }
        midi.measures.sort_by(|(a, _), (b, _)| a.0.total_cmp(&b.0));

        Ok(midi)
    }

    /// midly ends a track at the first violation of the file format. Some files have two of them, which this function works around: running status
    /// that continues after a meta event, and controller values of 128.
    fn add_track(&mut self, mut track: Vec<u8>, ticks_per_beat: f64) -> Result<(), Error> {
        let mut offset = 0;
        let mut running_status = None;
        let mut ticks = 0;
        while offset < track.len() {
            let mut events = EventIter::new(&track[offset..]);
            *events.running_status_mut() = running_status;
            let Some(Ok(event)) = events.next() else {
                // The delta time ends with its first byte below 0x80. The byte after it is the status, or the first data byte under running status.
                let data_byte = track[offset..]
                    .iter_mut()
                    .skip_while(|byte| **byte > MAX_DATA_BYTE)
                    .skip(2)
                    .take(2)
                    .find(|byte| **byte > MAX_DATA_BYTE)
                    .ok_or(Error::InvalidMidiEvent)?;
                *data_byte = MAX_DATA_BYTE;
                continue;
            };
            running_status = events.running_status().or(running_status);
            offset = track.len() - events.unread().len();

            ticks += u64::from(event.delta.as_int());
            let beat = Beat(ticks as f64 / ticks_per_beat);
            match event.kind {
                // A few files kept the notes of the original MIDI file here, all of which are in the note arrays as well.
                TrackEventKind::Midi {
                    message: MidiMessage::NoteOn { .. } | MidiMessage::NoteOff { .. },
                    ..
                } => {}
                TrackEventKind::Midi { channel, message } => self.messages.push(BgmEvent {
                    beat,
                    action: BgmAction::Midi { channel, message },
                }),
                TrackEventKind::Meta(MetaMessage::Tempo(microseconds)) => {
                    if microseconds == 0 {
                        return Err(Error::InvalidTempo);
                    }
                    self.tempos.push((beat, 60_000_000.0 / f64::from(microseconds.as_int())));
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(numerator, exponent, ..)) => {
                    if numerator == 0 || exponent > MAX_DENOMINATOR_EXPONENT {
                        return Err(Error::InvalidTimeSignature(numerator, exponent));
                    }
                    self.measures.push((beat, Beat(4.0 * f64::from(numerator) / f64::from(1 << exponent))));
                }
                TrackEventKind::Meta(MetaMessage::EndOfTrack) => break,
                _ => {}
            }
        }

        Ok(())
    }

    /// Measure boundaries up to `end`. A time signature starts a new measure even in the middle of one.
    pub fn bar_lines(&self, end: Beat) -> Vec<Beat> {
        let mut bar_lines = Vec::new();
        let mut changes = self.measures.iter().peekable();
        let mut measure = DEFAULT_MEASURE;
        let mut beat = Beat::default();
        while beat <= end {
            while let Some((_, length)) = changes.next_if(|(position, _)| *position <= beat) {
                measure = *length;
            }
            bar_lines.push(beat);
            beat = beat + measure;
            if let Some((position, _)) = changes.peek()
                && *position < beat
            {
                beat = *position;
            }
        }

        bar_lines
    }
}
