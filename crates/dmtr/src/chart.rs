//! Builds a chart from each playable pattern of a song pak.

use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
};

use ryg_animation::Animation;
use ryg_chart::{BgmAction, BgmEvent, Chart, ChartInfo, Note, SampleId, Sound, Timing, VoiceId};
use tracing::warn;

use crate::{
    Error, animation, directory,
    pak::{self, Pak},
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

/// What a chart needs besides its pattern.
#[derive(Default)]
struct Media {
    samples: HashMap<SampleId, Arc<[u8]>>,
    background: Option<Arc<Animation>>,
}

pub fn load(pak: &Pak) -> Result<Vec<Chart>, Error> {
    let mut sound_files = SoundFiles::new();
    // Neither the key mode nor the difficulty makes a difference to them.
    let mut backgrounds = HashMap::new();

    convert_patterns(pak, |file, pattern| {
        let background = backgrounds.entry(file.background_path()).or_insert_with_key(|path| {
            let background = animation::load(pak, path)
                .inspect_err(|error| warn!("{} is left out: {error}", String::from_utf8_lossy(path)))
                .ok()
                .flatten();
            background.map(Arc::new)
        });

        Ok(Media {
            samples: read_sounds(pak, file.directory, pattern, &mut sound_files)?,
            background: background.clone(),
        })
    })
}

/// Describes the charts of a pak that has nothing but patterns.
pub fn scan(pak: &Pak) -> Result<Vec<ChartInfo>, Error> {
    let charts = convert_patterns(pak, |_, _| Ok(Media::default()))?;

    Ok(charts.iter().map(Chart::info).collect())
}

/// The file `<song>_org_<difficulty>_<key mode>key.pt` of a playable pattern.
pub struct PatternFile<'a> {
    lanes: &'static [usize],
    difficulty: &'static str,
    /// In lower case.
    directory: &'a [u8],
    song: &'a [u8],
    entry: &'a pak::Entry,
}

/// The patterns of the charts that `load` returns, in the same order.
pub fn pattern_files(pak: &Pak) -> impl Iterator<Item = PatternFile<'_>> {
    let kinds = KEY_MODES.iter().flat_map(|lanes| DIFFICULTIES.map(|difficulty| (*lanes, difficulty)));

    kinds.flat_map(|(lanes, difficulty)| {
        let suffix = format!("_org_{difficulty}_{}key.pt", lanes.len()).to_ascii_lowercase();
        pak.entries().filter_map(move |(path, entry)| {
            let directory = directory(path);
            let song = path.strip_suffix(suffix.as_bytes())?.len();
            Some(PatternFile {
                lanes,
                difficulty,
                directory,
                song: &entry.path[directory.len()..song],
                entry,
            })
        })
    })
}

impl PatternFile<'_> {
    pub fn loading_scene_path(&self) -> Vec<u8> {
        self.timeline_path(&[self.difficulty.as_bytes(), b"_loading"].concat())
    }

    fn background_path(&self) -> Vec<u8> {
        self.timeline_path(&[self.song, b"_org"].concat())
    }

    /// Timelines are in the directory `BGA` next to the one of the patterns and the sounds.
    fn timeline_path(&self, name: &[u8]) -> Vec<u8> {
        let parent = directory(&self.directory[..self.directory.len().saturating_sub(1)]);

        [parent, b"bga\\", name, b".vcq"].concat().to_ascii_lowercase()
    }
}

fn convert_patterns(pak: &Pak, mut read_media: impl FnMut(&PatternFile, &Pattern) -> Result<Media, Error>) -> Result<Vec<Chart>, Error> {
    let mut charts = Vec::new();
    for file in pattern_files(pak) {
        let pattern = Pattern::parse(&file.entry.read()?)?;
        let Media { samples, background } = read_media(&file, &pattern)?;
        let Arrangement { notes, bgm, timing } = arrange(&pattern, file.lanes, &samples);

        charts.push(Chart {
            title: String::from_utf8_lossy(file.song).into_owned(),
            artist: String::new(),
            name: format!("{}KEY {}", file.lanes.len(), file.difficulty),
            level: None,
            lane_count: file.lanes.len() as u8,
            timing,
            notes,
            bgm,
            bar_lines: pattern.bar_lines,
            samples,
            background,
        });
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
                    .ok_or_else(|| Error::MissingFile(String::from_utf8_lossy(&path).into_owned()))?;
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
