//! Be-Music Source charts: `.bms`, `.bme`, `.bml` and `.pms` files.

mod control_flow;
mod encoding;
mod source;
mod title;

use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
    sync::Arc,
};

use ryg_chart::{Beat, BgmAction, BgmEvent, Chart, Note, SampleId, Sound, Timing, VoiceId};

use self::source::{Channel, Object, ObjectId, Source, channel};

/// Tempo of a file without a `#BPM`, from the original specification.
const DEFAULT_BPM: f64 = 130.0;

/// Extensions a sound may have instead of the one in its `#WAVxx`: packages are commonly converted without editing the charts.
const AUDIO_EXTENSIONS: [&str; 4] = ["wav", "ogg", "mp3", "flac"];
/// The same for pictures.
const IMAGE_EXTENSIONS: [&str; 4] = ["bmp", "png", "jpg", "jpeg"];

/// Channels of the lanes of each key mode, from left to right. 16 and 26 are the scratches.
///
/// The key mode is not declared reliably, so it is the first one here that has all channels in use. Nine keys is the layout of
/// `.pms` files; it comes before ten keys because its channels are a subset.
const KEY_MODES: [&[Channel]; 5] = [
    // 5 keys
    &[*b"16", *b"11", *b"12", *b"13", *b"14", *b"15"],
    // 7 keys
    &[*b"16", *b"11", *b"12", *b"13", *b"14", *b"15", *b"18", *b"19"],
    // 9 buttons
    &[*b"11", *b"12", *b"13", *b"14", *b"15", *b"22", *b"23", *b"24", *b"25"],
    // 10 keys
    &[
        *b"16", *b"11", *b"12", *b"13", *b"14", *b"15", *b"21", *b"22", *b"23", *b"24", *b"25", *b"26",
    ],
    ALL_LANES,
];

/// 14 keys
const ALL_LANES: &[Channel] = &[
    *b"16", *b"11", *b"12", *b"13", *b"14", *b"15", *b"18", *b"19", *b"21", *b"22", *b"23", *b"24", *b"25", *b"28", *b"29", *b"26",
];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the file has no BMS objects")]
    NoObjects,
    #[error("long notes in the #LNTYPE 2 notation are not supported")]
    UnsupportedLongNotes,
    #[error("{0} is missing")]
    MissingPicture(String),
}

/// A note of one key, before its lane is known.
struct KeyNote {
    beat: Beat,
    hold_end: Option<Beat>,
    id: ObjectId,
}

/// The sound files of the chart in `data`, by name. `find` looks up a file by its path relative to the chart.
pub fn sound_files<T>(data: &[u8], find: impl Fn(&str) -> Option<T>) -> HashMap<String, T> {
    let text = encoding::decode(data);
    let source = Source::parse(&control_flow::resolve(&text));

    source
        .wavs
        .values()
        .filter_map(|name| find_file(name, &AUDIO_EXTENSIONS, &find))
        .collect()
}

/// The image file to show while the chart in `data` is loaded, if it names one. `find` is that of `sound_files`.
pub fn stage_file<T>(data: &[u8], find: impl Fn(&str) -> Option<T>) -> Result<Option<T>, Error> {
    let text = encoding::decode(data);
    let name = Source::parse(&control_flow::resolve(&text)).stage_file;
    if name.is_empty() {
        return Ok(None);
    }
    let (_, file) = find_file(name, &IMAGE_EXTENSIONS, find).ok_or_else(|| Error::MissingPicture(name.into()))?;

    Ok(Some(file))
}

/// Loads the chart in `data`. `files` has the contents of its `sound_files`.
///
/// Sounds without a file are left out. Each `#WAVxx` has its own `SampleId`, even when several name the same file.
pub fn load(data: &[u8], files: &HashMap<String, Arc<[u8]>>) -> Result<Vec<Chart>, Error> {
    let text = encoding::decode(data);
    let source = Source::parse(&control_flow::resolve(&text));
    if source.measures.is_empty() {
        return Err(Error::NoObjects);
    }

    let samples: HashMap<SampleId, Arc<[u8]>> = source
        .wavs
        .iter()
        .filter_map(|(id, name)| {
            let (_, content) = find_file(name, &AUDIO_EXTENSIONS, |name| files.get(name).cloned())?;
            Some((SampleId::from(*id), content))
        })
        .collect();
    // Gains above 100% would need headroom that the samples do not have.
    let volume = source.volume.map_or(1.0, |percent| (percent / 100.0).min(1.0) as f32);
    let sound = |id: ObjectId| {
        let id = SampleId::from(id);
        samples.contains_key(&id).then_some(Sound::Sample {
            id,
            voice: VoiceId(id.0),
            volume,
            pan: 0.0,
        })
    };

    let mut background = source.objects(channel::BGM);
    let keys = key_notes(&source, &mut background)?;
    let lanes = KEY_MODES
        .into_iter()
        .find(|lanes| keys.iter().all(|(key, _)| lanes.contains(key) || !ALL_LANES.contains(key)))
        .unwrap_or(ALL_LANES);

    let mut notes = Vec::new();
    for (key, key_notes) in keys {
        let Some(lane) = lanes.iter().position(|channel| *channel == key) else {
            // Free zones, pedals and extra keys: there is nothing to hit, but their sounds belong to the song.
            background.extend(key_notes.into_iter().map(|note| Object {
                beat: note.beat,
                id: note.id,
            }));
            continue;
        };
        notes.extend(key_notes.into_iter().map(|note| Note {
            lane: lane as u8,
            beat: note.beat,
            hold_end: note.hold_end,
            sound: sound(note.id),
        }));
    }
    notes.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));

    let mut bgm: Vec<BgmEvent> = background
        .into_iter()
        .filter_map(|object| {
            Some(BgmEvent {
                beat: object.beat,
                action: BgmAction::Play(sound(object.id)?),
            })
        })
        .collect();
    bgm.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));

    let full_title = format!("{} {}", source.title, source.subtitle);
    let (title, chart_title) = title::split(full_title.trim());
    let difficulty = match source.difficulty.parse() {
        _ if title::has_difficulty(chart_title) => "",
        Ok(1) => "BEGINNER",
        Ok(2) => "NORMAL",
        Ok(3) => "HYPER",
        Ok(4) => "ANOTHER",
        Ok(5) => "INSANE",
        _ => "",
    };

    Ok(vec![Chart {
        title: title.into(),
        artist: source.artist.into(),
        name: [chart_title, difficulty, source.play_level]
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        level: source.play_level.parse().ok(),
        lane_count: lanes.len() as u8,
        timing: timing(&source),
        notes,
        bgm,
        bar_lines: source.measures,
        samples,
        background: None,
    }])
}

fn timing(source: &Source) -> Timing {
    // On a conflict the extended channel counts, being the one that can hold the exact tempo.
    let mut bpm_changes: Vec<(Beat, f64)> = source
        .objects(channel::BPM)
        .into_iter()
        .filter_map(|object| Some((object.beat, object.id.as_hex()?.into())))
        .collect();
    bpm_changes.extend(
        source
            .objects(channel::EXTENDED_BPM)
            .into_iter()
            .filter_map(|object| Some((object.beat, *source.bpms.get(&object.id)?))),
    );
    let stops: Vec<(Beat, Beat)> = source
        .objects(channel::STOP)
        .into_iter()
        .filter_map(|object| Some((object.beat, *source.stops.get(&object.id)?)))
        .collect();

    Timing::new(source.bpm.unwrap_or(DEFAULT_BPM), &bpm_changes, &stops)
}

/// Notes by the visible channel of their key. Notes that cannot be played because the key is being held go to `background`.
fn key_notes(source: &Source, background: &mut Vec<Object>) -> Result<Vec<(Channel, Vec<KeyNote>)>, Error> {
    let keys: BTreeSet<Channel> = source
        .channels()
        .filter_map(|channel| match channel {
            [b'1' | b'2', _] => Some(channel),
            [b'5', key] => Some([b'1', key]),
            [b'6', key] => Some([b'2', key]),
            _ => None,
        })
        .collect();

    let mut result = Vec::new();
    for key in keys {
        let [side, number] = key;
        let long_objects = source.objects([side + (b'5' - b'1'), number]);
        if !long_objects.is_empty() && matches!(source.long_note_type.parse(), Ok(2)) {
            return Err(Error::UnsupportedLongNotes);
        }

        // Every second object ends the long note started by the one before; its own sound is not played.
        let mut notes: Vec<KeyNote> = long_objects
            .chunks(2)
            .map(|pair| KeyNote {
                beat: pair[0].beat,
                hold_end: pair.get(1).map(|end| end.beat),
                id: pair[0].id,
            })
            .collect();

        let mut visible_notes: Vec<KeyNote> = Vec::new();
        for object in source.objects(key) {
            if Some(object.id) != source.long_note_end {
                visible_notes.push(KeyNote {
                    beat: object.beat,
                    hold_end: None,
                    id: object.id,
                });
            } else if let Some(start) = visible_notes.last_mut().filter(|note| note.hold_end.is_none()) {
                start.hold_end = Some(object.beat);
            }
        }

        let long_note_count = notes.len();
        for note in visible_notes {
            let long_notes = &notes[..long_note_count];
            let next = long_notes.partition_point(|long| long.hold_end.unwrap_or(long.beat) < note.beat);
            if long_notes.get(next).is_some_and(|long| long.beat <= note.hold_end.unwrap_or(note.beat)) {
                background.push(Object {
                    beat: note.beat,
                    id: note.id,
                });
            } else {
                notes.push(note);
            }
        }

        if !notes.is_empty() {
            result.push((key, notes));
        }
    }

    Ok(result)
}

/// The first file `find` has of those that may hold what is called `name` in a chart, with the name it was found by. It may have any of the
/// `extensions` instead of its own.
fn find_file<T>(name: &str, extensions: &[&str], find: impl Fn(&str) -> Option<T>) -> Option<(String, T)> {
    let name = name.replace('\\', "/");
    let alternatives: Vec<_> = extensions
        .iter()
        .map(|extension| Path::new(&name).with_extension(extension).to_string_lossy().into_owned())
        .collect();

    [name]
        .into_iter()
        .chain(alternatives)
        .find_map(|candidate| find(&candidate).map(|file| (candidate, file)))
}
