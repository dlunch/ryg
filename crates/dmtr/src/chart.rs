//! Builds a chart from a pattern and the files that belong to it.

use std::{
    collections::{BTreeMap, HashMap, btree_map, hash_map},
    sync::Arc,
};

use ryg_animation::Animation;
use ryg_chart::{BgmAction, BgmEvent, Chart, ChartInfo, Note, SampleId, Sound, Timing, VoiceId};
use ryg_vfs::{FilePath, Vfs};
use tracing::warn;

use crate::{
    Error, movie,
    pattern::{Event, Pattern, Volume},
    timeline,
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
/// The instrument that is the music of a song with a movie. The movie starts along with it.
const BACKING_TRACK: u16 = 1;
const DIFFICULTIES: [&str; 4] = ["NM", "HD", "MX", "SC"];

/// The parts of a pattern file's name, `<song>_org_<difficulty>_<key mode>key.pt`. The game does not offer patterns with other names.
struct PatternName<'a> {
    song: &'a str,
    /// Indices into `KEY_MODES` and `DIFFICULTIES`.
    key_mode: usize,
    difficulty: usize,
}

impl<'a> PatternName<'a> {
    fn parse(path: &'a FilePath) -> Option<Self> {
        let name = path.file_name();
        let lowercase_name = name.to_ascii_lowercase();
        let mut kinds = (0..KEY_MODES.len()).flat_map(|key_mode| (0..DIFFICULTIES.len()).map(move |difficulty| (key_mode, difficulty)));

        kinds.find_map(|(key_mode, difficulty)| {
            let suffix = format!("_org_{}_{}key.pt", DIFFICULTIES[difficulty], KEY_MODES[key_mode].len()).to_ascii_lowercase();
            let song = lowercase_name.strip_suffix(&suffix)?.len();

            Some(Self {
                song: &name[..song],
                key_mode,
                difficulty,
            })
        })
    }
}

/// Whether `load` takes the file at `path`.
pub fn is_pattern_file(path: &FilePath) -> bool {
    PatternName::parse(path).is_some()
}

/// The files that `load` takes, by key mode and then from easy to hard.
pub fn pattern_files(files: &Vfs) -> Vec<FilePath> {
    let names = files.paths().filter_map(|path| Some((path, PatternName::parse(path)?)));
    let mut patterns: Vec<_> = names.map(|(path, name)| (name.key_mode, name.difficulty, path.clone())).collect();
    patterns.sort();

    patterns.into_iter().map(|(_, _, path)| path).collect()
}

/// Loads the pattern at `path` with its sounds and its background.
pub fn load(files: &Vfs, path: &FilePath) -> Result<Chart, Error> {
    let name = PatternName::parse(path).ok_or(Error::NotPattern)?;
    let pattern = Pattern::parse(&files.read(path)?)?;
    let samples = read_sounds(files, path, &pattern)?;
    let movie_start = pattern.first_note_of(BACKING_TRACK);
    let chart = convert(&name, pattern, samples);
    let background = load_background(files, path, &name, movie_start.map(|beat| chart.timing.time_at(beat)));

    Ok(Chart {
        background: background
            .inspect_err(|error| warn!("the background is left out: {error}"))
            .ok()
            .flatten()
            .map(Arc::new),
        ..chart
    })
}

/// A movie, or else a timeline.
fn load_background(files: &Vfs, pattern: &FilePath, name: &PatternName, movie_start: Option<f64>) -> Result<Option<Animation>, Error> {
    let movie_clip = animation_path(pattern, &format!("{}_org.vci", name.song));
    match movie_start {
        Some(start) if files.contains(&movie_clip) => movie::load(files, &movie_clip, start),
        _ => timeline::load(files, &animation_path(pattern, &format!("{}_org.vcq", name.song))),
    }
}

/// Describes the chart that `load` returns, without the files the pattern refers to.
pub fn scan(files: &Vfs, path: &FilePath) -> Result<ChartInfo, Error> {
    let name = PatternName::parse(path).ok_or(Error::NotPattern)?;
    let pattern = Pattern::parse(&files.read(path)?)?;

    Ok(convert(&name, pattern, HashMap::new()).info())
}

/// The animation that the game shows, over and over, while it loads the pattern at `path`.
pub fn loading_scene(files: &Vfs, path: &FilePath) -> Result<Option<Animation>, Error> {
    let name = PatternName::parse(path).ok_or(Error::NotPattern)?;

    timeline::load(files, &animation_path(path, &format!("{}_loading.vcq", DIFFICULTIES[name.difficulty])))
}

/// Animations are in the directory `BGA` next to the one of the patterns and the sounds.
fn animation_path(pattern: &FilePath, file_name: &str) -> FilePath {
    pattern.directory().sibling(&format!("BGA/{file_name}"))
}

/// The chart without its background.
fn convert(name: &PatternName, pattern: Pattern, samples: HashMap<SampleId, Arc<[u8]>>) -> Chart {
    let lanes = KEY_MODES[name.key_mode];
    let Arrangement { notes, bgm, timing } = arrange(&pattern, lanes, &samples);

    Chart {
        title: name.song.into(),
        artist: String::new(),
        name: format!("{}KEY {}", lanes.len(), DIFFICULTIES[name.difficulty]),
        level: None,
        lane_count: lanes.len() as u8,
        timing,
        notes,
        bgm,
        bar_lines: pattern.bar_lines,
        samples,
        background: None,
    }
}

/// Contents of the instruments the pattern plays. A few notes refer to instruments that are not defined, which the game leaves silent.
fn read_sounds(files: &Vfs, path: &FilePath, pattern: &Pattern) -> Result<HashMap<SampleId, Arc<[u8]>>, Error> {
    let mut samples = HashMap::new();
    // Several instruments may be the same file.
    let mut contents: BTreeMap<FilePath, Arc<[u8]>> = BTreeMap::new();
    for (_, event) in pattern.tracks.iter().flatten() {
        let Event::Note(note) = event else { continue };
        let Some(file_name) = pattern.instruments.get(&note.instrument) else {
            continue;
        };
        let hash_map::Entry::Vacant(sample) = samples.entry(sample_id(note.instrument)) else {
            continue;
        };

        let content = match contents.entry(path.sibling(file_name)) {
            btree_map::Entry::Occupied(content) => content.get().clone(),
            btree_map::Entry::Vacant(content) => {
                let read = files.read(content.key())?;
                content.insert(read).clone()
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
