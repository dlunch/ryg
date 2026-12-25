//! Builds a chart from each playable pattern of a song pak.

use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
};

use ryg_chart::{BgmAction, BgmEvent, Chart, ChartInfo, Note, SampleId, Sound, Timing, VoiceId};

use crate::{
    Error,
    pak::Pak,
    pattern::{Event, Pattern, Volume},
};

/// Tracks the player gets in each key mode, as lanes from left to right. The other tracks play by themselves.
/// That track 10 is the leftmost lane and 11 the rightmost is inferred from the panning and the note sequences of the patterns.
const KEY_MODES: [&[usize]; 5] = [
    &[3, 4, 5, 6],
    &[3, 4, 5, 6, 7],
    &[3, 4, 5, 6, 7, 8],
    &[10, 3, 4, 5, 6, 7, 11],
    &[10, 3, 4, 5, 6, 7, 8, 11],
];
const DIFFICULTIES: [&str; 4] = ["NM", "HD", "MX", "SC"];

/// Sound files read so far, by lower-case path. The patterns of a song share most of them.
type SoundFiles = HashMap<Vec<u8>, Arc<[u8]>>;

pub fn load(pak: &Pak) -> Result<Vec<Chart>, Error> {
    let mut files = SoundFiles::new();

    convert_patterns(pak, |directory, pattern| read_sounds(pak, directory, pattern, &mut files))
}

/// Describes the charts of a pak that has no sounds.
pub fn scan(pak: &Pak) -> Result<Vec<ChartInfo>, Error> {
    let charts = convert_patterns(pak, |_, _| Ok(HashMap::new()))?;

    Ok(charts.iter().map(Chart::info).collect())
}

/// `read_sounds` returns the samples of a pattern, given the directory it is in.
fn convert_patterns(
    pak: &Pak,
    mut read_sounds: impl FnMut(&[u8], &Pattern) -> Result<HashMap<SampleId, Arc<[u8]>>, Error>,
) -> Result<Vec<Chart>, Error> {
    let mut charts = Vec::new();
    for tracks in KEY_MODES {
        for difficulty in DIFFICULTIES {
            // Only the file name tells the key mode and the difficulty.
            let suffix = format!("_org_{difficulty}_{}key.pt", tracks.len()).to_ascii_lowercase();
            for (path, entry) in pak.entries().filter(|(path, _)| path.ends_with(suffix.as_bytes())) {
                let directory = &path[..path.iter().rposition(|byte| *byte == b'\\').map_or(0, |separator| separator + 1)];
                let song = &entry.path[directory.len()..path.len() - suffix.len()];
                let pattern = Pattern::parse(&entry.read()?)?;
                let samples = read_sounds(directory, &pattern)?;
                let Arrangement { notes, bgm, timing } = arrange(&pattern, tracks, &samples);

                charts.push(Chart {
                    title: String::from_utf8_lossy(song).into_owned(),
                    artist: String::new(),
                    name: format!("{}KEY {difficulty}", tracks.len()),
                    level: None,
                    lane_count: tracks.len() as u8,
                    timing,
                    notes,
                    bgm,
                    bar_lines: pattern.bar_lines,
                    samples,
                });
            }
        }
    }

    Ok(charts)
}

/// Contents of the instruments the pattern plays. A few notes refer to instruments that are not defined, which the game leaves silent.
fn read_sounds(pak: &Pak, directory: &[u8], pattern: &Pattern, files: &mut SoundFiles) -> Result<HashMap<SampleId, Arc<[u8]>>, Error> {
    let mut samples = HashMap::new();
    for (_, event) in pattern.tracks.iter().flatten() {
        let Event::Note(note) = event else { continue };
        let Some(file_name) = pattern.instruments.get(&note.instrument) else {
            continue;
        };
        let Entry::Vacant(sample) = samples.entry(sample_id(note.instrument)) else {
            continue;
        };

        let path = [directory, &file_name.to_ascii_lowercase()].concat();
        let content = match files.get(&path) {
            Some(content) => content.clone(),
            None => {
                let entry = pak
                    .entry(&path)
                    .ok_or_else(|| Error::MissingSound(String::from_utf8_lossy(&path).into_owned()))?;
                let content: Arc<[u8]> = entry.read()?.into();
                files.insert(path, content.clone());
                content
            }
        };
        sample.insert(content);
    }

    Ok(samples)
}

struct Arrangement {
    timing: Timing,
    notes: Vec<Note>,
    bgm: Vec<BgmEvent>,
}

/// Turns the tracks in `lanes` into notes and the others into background music.
fn arrange(pattern: &Pattern, lanes: &[usize], samples: &HashMap<SampleId, Arc<[u8]>>) -> Arrangement {
    let mut tempo_changes = Vec::new();
    let mut notes: Vec<Note> = Vec::new();
    let mut bgm = Vec::new();
    for (index, track) in pattern.tracks.iter().enumerate() {
        let lane = lanes.iter().position(|track| *track == index);
        let mut track_volume = Volume::FULL;
        // Start and end of the last note placed in the lane.
        let mut last = None;
        for &(beat, ref event) in track {
            let note = match event {
                Event::Tempo(tempo) => {
                    tempo_changes.push((beat, *tempo));
                    continue;
                }
                Event::TrackVolume(volume) => {
                    track_volume = *volume;
                    continue;
                }
                Event::Note(note) => note,
            };
            let id = sample_id(note.instrument);
            let sound = samples.contains_key(&id).then(|| Sound::Sample {
                id,
                // Whatever a track plays is cut off by its next note, even when that plays another instrument.
                voice: VoiceId(index as u32),
                volume: note.volume.gain(track_volume),
                pan: note.pan.position(),
            });

            // Some patterns have two notes at one position of a lane. The second one cannot be hit, so it plays by itself.
            let is_free = last.is_none_or(|(start, end)| beat > start && beat >= end);
            match lane {
                Some(lane) if is_free => {
                    last = Some((beat, note.hold_end.unwrap_or(beat)));
                    notes.push(Note {
                        lane: lane as u8,
                        beat,
                        hold_end: note.hold_end,
                        sound,
                    });
                }
                _ => bgm.extend(sound.map(|sound| BgmEvent {
                    beat,
                    action: BgmAction::Play(sound),
                })),
            }
        }
    }
    notes.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));
    bgm.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));

    Arrangement {
        timing: Timing::new(pattern.tempo, &tempo_changes, &[]),
        notes,
        bgm,
    }
}

fn sample_id(instrument: u16) -> SampleId {
    SampleId(instrument.into())
}
