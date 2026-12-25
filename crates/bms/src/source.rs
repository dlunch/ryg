use std::collections::HashMap;

use ryg_chart::{Beat, SampleId};

const BEATS_PER_WHOLE_NOTE: f64 = 4.0;
/// `#STOPxx` lengths are in 192nds of a whole note.
const STOP_UNITS_PER_BEAT: f64 = 192.0 / BEATS_PER_WHOLE_NOTE;

/// Two-character number of the channel that a `#mmmcc:` line places its objects on.
pub type Channel = [u8; 2];

pub mod channel {
    use super::Channel;

    pub const BGM: Channel = *b"01";
    pub const MEASURE_LENGTH: Channel = *b"02";
    pub const BPM: Channel = *b"03";
    /// Pictures.
    pub const BASE: Channel = *b"04";
    /// Pictures that are shown after a miss.
    pub const MISS: Channel = *b"06";
    /// Pictures over those of `BASE`. What is black in them is transparent.
    pub const LAYER: Channel = *b"07";
    pub const EXTENDED_BPM: Channel = *b"08";
    pub const STOP: Channel = *b"09";
}

/// Two-character index of a `#WAVxx`, `#BMPxx`, `#BPMxx` or `#STOPxx` definition.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ObjectId([u8; 2]);

impl ObjectId {
    const REST: ObjectId = ObjectId(*b"00");
    /// The picture that is shown after a miss until there is an object on the channel for it.
    pub const DEFAULT_MISS: ObjectId = ObjectId(*b"00");

    fn parse(digits: [u8; 2], case_sensitive: bool) -> Option<Self> {
        if !digits.iter().all(u8::is_ascii_alphanumeric) {
            return None;
        }

        Some(Self(if case_sensitive {
            digits
        } else {
            digits.map(|digit| digit.to_ascii_uppercase())
        }))
    }

    /// Value of an object on the BPM channel, which is the tempo itself.
    pub fn as_hex(self) -> Option<u32> {
        let [high, low] = self.0.map(|digit| char::from(digit).to_digit(16));

        Some(high? * 16 + low?)
    }
}

impl From<ObjectId> for SampleId {
    fn from(id: ObjectId) -> Self {
        SampleId(u16::from_be_bytes(id.0).into())
    }
}

pub struct Object {
    pub beat: Beat,
    pub id: ObjectId,
}

/// The commands of a BMS file that matter for playing it. Of duplicate definitions, the last one counts.
#[derive(Default)]
pub struct Source<'a> {
    pub title: &'a str,
    pub subtitle: &'a str,
    pub artist: &'a str,
    pub difficulty: &'a str,
    pub play_level: &'a str,
    /// `#STAGEFILE`: the picture to show while the song is loaded.
    pub stage_file: &'a str,
    pub bpm: Option<f64>,
    /// `#VOLWAV`, in percent.
    pub volume: Option<f64>,
    /// `#LNOBJ`: marks the end of the long note that starts at the preceding object.
    pub long_note_end: Option<ObjectId>,
    /// `#LNTYPE`
    pub long_note_type: &'a str,
    pub wavs: HashMap<ObjectId, &'a str>,
    pub bmps: HashMap<ObjectId, &'a str>,
    pub bpms: HashMap<ObjectId, f64>,
    pub stops: HashMap<ObjectId, Beat>,
    /// Start of every measure, followed by the end of the last one.
    pub measures: Vec<Beat>,
    case_sensitive_ids: bool,
    messages: Vec<Message<'a>>,
}

struct Message<'a> {
    measure: usize,
    channel: Channel,
    data: &'a str,
}

impl<'a> Source<'a> {
    pub fn parse(commands: &[&'a str]) -> Self {
        let mut source = Self {
            // Decides how every index is read, wherever it appears in the file.
            case_sensitive_ids: commands
                .iter()
                .filter_map(|command| command.split_once(char::is_whitespace))
                .any(|(name, value)| name.eq_ignore_ascii_case("BASE") && value.trim() == "62"),
            ..Self::default()
        };
        let mut measure_lengths = HashMap::new();

        for command in commands {
            if let Some(message) = Message::parse(command) {
                if message.channel != channel::MEASURE_LENGTH {
                    source.messages.push(message);
                } else if let Some(length) = positive_number(message.data) {
                    measure_lengths.insert(message.measure, length);
                }
                continue;
            }

            let (name, value) = command.split_once(char::is_whitespace).unwrap_or((command, ""));
            source.define(name, value.trim());
        }

        if let Some(last_measure) = source.messages.iter().map(|message| message.measure).max() {
            let mut start = Beat::default();
            source.measures.push(start);
            for measure in 0..=last_measure {
                start = start + Beat(measure_lengths.get(&measure).unwrap_or(&1.0) * BEATS_PER_WHOLE_NOTE);
                source.measures.push(start);
            }
        }

        source
    }

    fn define(&mut self, name: &str, value: &'a str) {
        match name.to_ascii_uppercase().as_str() {
            "TITLE" => self.title = value,
            "SUBTITLE" => self.subtitle = value,
            "ARTIST" => self.artist = value,
            "DIFFICULTY" => self.difficulty = value,
            "PLAYLEVEL" => self.play_level = value,
            "STAGEFILE" => self.stage_file = value,
            "BPM" => self.bpm = positive_number(value),
            "VOLWAV" => self.volume = positive_number(value),
            "LNOBJ" => {
                let digits = value.as_bytes().try_into().ok();
                self.long_note_end = digits.and_then(|digits| ObjectId::parse(digits, self.case_sensitive_ids));
            }
            "LNTYPE" => self.long_note_type = value,
            _ => self.define_indexed(name, value),
        }
    }

    fn define_indexed(&mut self, name: &str, value: &'a str) {
        let Some((kind, digits)) = name.as_bytes().split_last_chunk::<2>() else {
            return;
        };
        let Some(id) = ObjectId::parse(*digits, self.case_sensitive_ids) else {
            return;
        };

        match kind.to_ascii_uppercase().as_slice() {
            b"WAV" if !value.is_empty() => {
                self.wavs.insert(id, value);
            }
            b"BMP" if !value.is_empty() => {
                self.bmps.insert(id, value);
            }
            b"BPM" | b"EXBPM" => {
                // Negative tempos and stops are tricks relying on the bugs of particular players.
                if let Some(bpm) = positive_number(value) {
                    self.bpms.insert(id, bpm);
                }
            }
            b"STOP" => {
                if let Some(length) = positive_number(value) {
                    self.stops.insert(id, Beat(length / STOP_UNITS_PER_BEAT));
                }
            }
            _ => {}
        }
    }

    pub fn channels(&self) -> impl Iterator<Item = Channel> {
        self.messages.iter().map(|message| message.channel)
    }

    /// Objects placed on `channel`, sorted.
    pub fn objects(&self, channel: Channel) -> Vec<Object> {
        let mut objects = Vec::new();
        for message in self.messages.iter().filter(|message| message.channel == channel) {
            let start = self.measures[message.measure];
            let length = self.measures[message.measure + 1] - start;
            let (slots, _) = message.data.as_bytes().as_chunks::<2>();
            let slot_count = slots.len() as f64;
            for (slot, digits) in slots.iter().enumerate() {
                let Some(id) = ObjectId::parse(*digits, self.case_sensitive_ids).filter(|id| *id != ObjectId::REST) else {
                    continue;
                };
                // Dividing first gives the same position whichever subdivision a line uses.
                let beat = start + Beat(length.0 * (slot as f64 / slot_count));
                objects.push(Object { beat, id });
            }
        }
        objects.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));

        // Lines of a measure overlay each other, except on the BGM channel where they sound together.
        if channel != channel::BGM {
            objects.dedup_by(|later, earlier| {
                let same_position = later.beat == earlier.beat;
                if same_position {
                    earlier.id = later.id;
                }
                same_position
            });
        }

        objects
    }
}

impl<'a> Message<'a> {
    fn parse(command: &'a str) -> Option<Self> {
        let (head, data) = command.split_once(':')?;
        let (measure, channel) = head.as_bytes().split_first_chunk::<3>()?;
        if !measure.iter().all(u8::is_ascii_digit) {
            return None;
        }

        Some(Self {
            measure: measure.iter().fold(0, |number, digit| number * 10 + usize::from(digit - b'0')),
            channel: channel.to_ascii_uppercase().try_into().ok()?,
            data: data.split_whitespace().next().unwrap_or(""),
        })
    }
}

fn positive_number(value: &str) -> Option<f64> {
    value.parse().ok().filter(|number: &f64| number.is_finite() && *number > 0.0)
}
