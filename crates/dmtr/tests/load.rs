mod clips;

use std::sync::Arc;

use clips::{VALUES, clip};
use glam::Vec2;
use ryg_chart::{Beat, BgmAction, Chart, Sound, VoiceId};
use ryg_dmtr::{Error, load, pattern_files, scan};
use ryg_vfs::Vfs;

fn event(tick: u32, kind: u8, payload: [u8; 6]) -> Vec<u8> {
    [&tick.to_le_bytes()[..], &[kind], &payload].concat()
}

fn note(tick: u32, instrument: u8, volume: u8, pan: u8, duration: u16) -> Vec<u8> {
    let [low, high] = duration.to_le_bytes();
    event(tick, 1, [instrument, volume, pan, 0, low, high])
}

fn track_volume(tick: u32, volume: u8) -> Vec<u8> {
    event(tick, 2, [volume, 0, 0, 0, 0, 0])
}

fn tempo(tick: u32, tempo: f32) -> Vec<u8> {
    let [a, b, c, d] = tempo.to_le_bytes();
    event(tick, 3, [a, b, c, d, 0, 0])
}

/// A pattern in the unencrypted layout, at 120 bpm and 192 ticks per measure, three measures long. Instrument 1 is `Kick.ogg` and 2 is `snare.ogg`.
fn pattern(events: &[(usize, Vec<u8>)]) -> Vec<u8> {
    let mut file = b"PTFF\x00\x06".to_vec();
    file.extend(192u16.to_le_bytes());
    file.extend(120f32.to_le_bytes());
    file.extend(23u16.to_le_bytes());
    file.extend(576u32.to_le_bytes());
    file.extend(6f32.to_le_bytes());
    file.extend(2u16.to_le_bytes());
    for (index, name) in [(1, "Kick.ogg"), (2, "snare.ogg")] {
        file.extend([index, 0]);
        file.extend(name.as_bytes());
        file.resize(file.len() + 64 - name.len(), 0);
    }
    for track in 0..23 {
        let events: Vec<u8> = events
            .iter()
            .filter(|(index, _)| *index == track)
            .flat_map(|(_, event)| event.clone())
            .collect();
        file.extend(b"EZTR");
        file.extend([0; 70]);
        file.extend((events.len() as u32).to_le_bytes());
        file.extend(events);
    }
    file
}

const KICK: &[u8] = b"contents of kick.ogg";
const SNARE: &[u8] = b"contents of snare.ogg";

fn directory(contents: &[(&str, &[u8])]) -> Vfs {
    let mut files = Vfs::default();
    for (path, content) in contents {
        files.insert((*path).into(), Arc::<[u8]>::from(*content));
    }
    files
}

/// Loads all patterns among the given files.
fn load_files(contents: &[(&str, &[u8])]) -> Result<Vec<Chart>, Error> {
    let files = directory(contents);
    pattern_files(&files).iter().map(|path| load(&files, path)).collect()
}

/// Loads patterns that are next to both sounds.
fn load_patterns(patterns: &[(&str, &[u8])]) -> Vec<Chart> {
    let sounds = [("Song\\test\\SND\\kick.OGG", KICK), ("Song\\test\\SND\\Snare.ogg", SNARE)];
    load_files(&[patterns, &sounds].concat()).unwrap()
}

/// `(content, volume, pan)`.
fn heard(chart: &Chart, sound: Sound) -> (&[u8], f32, f32) {
    let Sound::Sample { id, volume, pan, .. } = sound else {
        panic!("not a sample")
    };
    (&chart.samples[&id], volume, pan)
}

/// `(lane, beat, hold end)`.
fn placed(chart: &Chart) -> Vec<(u8, f64, Option<f64>)> {
    chart
        .notes
        .iter()
        .map(|note| (note.lane, note.beat.0, note.hold_end.map(|end| end.0)))
        .collect()
}

fn background(chart: &Chart) -> Vec<(f64, &[u8])> {
    chart
        .bgm
        .iter()
        .map(|event| {
            let BgmAction::Play(sound) = event.action else { panic!("not a sound") };
            (event.beat.0, heard(chart, sound).0)
        })
        .collect()
}

#[test]
fn lays_out_tracks_by_key_mode() {
    let events: Vec<_> = (0..12).map(|track| (track as usize, note(track * 48, 1, 127, 64, 6))).collect();
    let pattern = pattern(&events);
    let charts = load_patterns(&[
        ("Song\\test\\SND\\Test_ORG_SC_4KEY.pt", &pattern),
        ("Song\\test\\SND\\Test_ORG_NM_8KEY.pt", &pattern),
        ("Song\\test\\SND\\Test_ORG_HD_4KEY.PT", &pattern),
        ("Song\\test\\SND\\test_rmx.pt", &pattern),
    ]);

    let names: Vec<_> = charts
        .iter()
        .map(|chart| (chart.title.as_str(), chart.name.as_str(), chart.lane_count))
        .collect();
    assert_eq!(names, [("Test", "4KEY HD", 4), ("Test", "4KEY SC", 4), ("Test", "8KEY NM", 8)]);
    let positions = |chart| placed(chart).iter().map(|(lane, beat, _)| (*lane, *beat)).collect::<Vec<_>>();
    assert_eq!(positions(&charts[0]), [(0, 3.0), (1, 4.0), (2, 5.0), (3, 6.0)]);
    assert_eq!(
        positions(&charts[2]),
        [(1, 3.0), (2, 4.0), (3, 5.0), (4, 6.0), (5, 7.0), (6, 8.0), (0, 10.0), (7, 11.0)]
    );
    assert_eq!(background(&charts[2]), [(0.0, KICK), (1.0, KICK), (2.0, KICK), (9.0, KICK)]);
}

#[test]
fn converts_timing_holds_and_levels() {
    let pattern = pattern(&[
        (0, tempo(192, 240.0)),
        (3, note(0, 1, 127, 64, 6)),
        (3, track_volume(48, 0)),
        (3, note(48, 2, 127, 127, 7)),
        (4, note(96, 9, 127, 64, 48)),
        (22, note(24, 2, 127, 0, 200)),
    ]);
    let chart = &load_patterns(&[("Song\\test\\SND\\test_ORG_NM_5KEY.pt", &pattern)])[0];

    assert_eq!(chart.bar_lines, [Beat(0.0), Beat(4.0), Beat(8.0), Beat(12.0)]);
    assert_eq!(chart.timing.time_at(Beat(8.0)), 3.0);
    assert_eq!(placed(chart), [(0, 0.0, None), (0, 1.0, Some(1.0 + 7.0 / 48.0)), (1, 2.0, Some(3.0))]);
    assert_eq!(background(chart), [(0.5, SNARE)]);

    let (content, volume, pan) = heard(chart, chart.notes[0].sound.unwrap());
    assert_eq!((content, volume), (KICK, 1.0));
    assert!((pan - 0.0867).abs() < 0.0001, "{pan}");
    // The silent track takes 50 dB off, and the far right 100 dB off the left channel.
    let (content, volume, pan) = heard(chart, chart.notes[1].sound.unwrap());
    assert_eq!(content, SNARE);
    assert!((volume - 0.003162).abs() < 0.000001, "{volume}");
    assert!((pan - 0.99999).abs() < 0.000001, "{pan}");
    // Instrument 9 is not defined.
    assert!(chart.notes[2].sound.is_none());
}

#[test]
fn plays_notes_in_an_occupied_lane_by_themselves() {
    let pattern = pattern(&[
        (3, note(0, 1, 127, 64, 6)),
        (3, note(0, 2, 127, 64, 48)),
        (3, note(48, 1, 127, 64, 48)),
        (3, note(72, 2, 127, 64, 6)),
        (3, note(96, 1, 127, 64, 6)),
    ]);
    let chart = &load_patterns(&[("Song\\test\\SND\\test_ORG_NM_4KEY.pt", &pattern)])[0];

    assert_eq!(placed(chart), [(0, 0.0, None), (0, 1.0, Some(2.0)), (0, 2.0, None)]);
    assert_eq!(background(chart), [(0.0, SNARE), (1.5, SNARE)]);
}

#[test]
fn decrypts_patterns() {
    let pattern: Vec<u8> = ENCRYPTED_PATTERN
        .split_whitespace()
        .collect::<String>()
        .as_bytes()
        .chunks(2)
        .map(|digits| u8::from_str_radix(str::from_utf8(digits).unwrap(), 16).unwrap())
        .collect();
    let chart = &load_patterns(&[("Song\\test\\SND\\test_ORG_NM_4KEY.pt", &pattern)])[0];

    assert_eq!(chart.timing.time_at(Beat(5.0)), 2.0);
    assert_eq!(placed(chart), [(0, 0.0, None), (0, 2.0, Some(3.0))]);
    let sounds: Vec<_> = chart.notes.iter().map(|note| heard(chart, note.sound.unwrap()).0).collect();
    assert_eq!(sounds, [KICK, SNARE]);
}

/// In the current layout at 150 bpm: taps instrument 1, `Kick.ogg`, at tick 0 and holds instrument 300, `snare.ogg`, from tick 96 to 144, both on
/// track 3. Encrypted by a separate implementation that reads the patterns of the game.
const ENCRYPTED_PATTERN: &str = "
    505446460100c0000000f042040080010000cdcc4c400200a5f73a2a818eab086fb97bad97340443141487d8be023e0c588c1be3fdd61f05bff1ef665f945aa7ec2c60f3
    7e6093bcb6e153185ed01ad3eac7f86004b167d140239caceb9bed26da08df782f7baddd0c39ca5288156c1910ed2afd41b94ef53dc4750d41b6eea41655d868846c1e28
    203b070c991d700aa60a48d629438d102f8a23fa7dd3d9121032716b92b0663498fb13bdd83827eb5e0bb27a542a527f36f7dc5c9a97544858c7b1e6723abfd3706e619c
    31056251ddc7b6431e3cd4b50f69c76dfefd7e92ae5258338935114ae4df46a7d4927262ebd8baf329117bb1d3c4a317efa79918b4a7e37e25a63c2efc58e1c1f1ef8014
    d71b861ce061720025550cfab4336c3635b7ef9ed4c16f0d7e30ec6fa4aea6c56829086bac2464a52b4e603837ea83ca059eb105699bcf30e1abe2b3cdf4f361b64b4bc2
    ac938c810bbe03ea932415f107c5b16548c4a5a9367c7c936e445a5561e92746d7b1ecda93736720365f930a315f2f8a79e7315b1135d591b086ab77f539fe52fd678c7f
    f6c140dc58fe722a6ad3998e77fc7ff46824463d63f145a2d54cb4fa07dc372880532434cf1509f092a03c9bfe7f348cbc1e3934620b07eff5dd92aa8a4c148bb8b6c569
    0f22188efb04ffff80080e3795c301006dce9cd4e60cf9942f9d7ac2f477bb3f99372a6c542d29174b06cd4fa3c214f75086d9aa
";

#[test]
fn gives_each_track_a_voice() {
    let pattern = pattern(&[
        (3, note(0, 1, 127, 64, 6)),
        (3, note(48, 2, 127, 64, 6)),
        (4, note(96, 1, 127, 64, 6)),
        (22, note(0, 1, 127, 64, 6)),
    ]);
    let chart = &load_patterns(&[("Song\\test\\SND\\test_ORG_NM_4KEY.pt", &pattern)])[0];

    let voice = |sound| {
        let Sound::Sample { voice, .. } = sound else { panic!("not a sample") };
        voice
    };
    let notes: Vec<_> = chart.notes.iter().map(|note| voice(note.sound.unwrap())).collect();
    assert_eq!(notes, [VoiceId(3), VoiceId(3), VoiceId(4)]);
    let BgmAction::Play(sound) = chart.bgm[0].action else {
        panic!("not a sound")
    };
    assert_eq!(voice(sound), VoiceId(22));
}

#[test]
fn loads_the_background_of_the_song() {
    let pattern = pattern(&[]);
    let timeline = [&b"VCQF\x00\x02\x00\x00"[..], &[0; 80]].concat();
    let has_background = |timeline: &[u8]| {
        let charts = load_files(&[
            ("Song\\test\\SND\\Test_ORG_NM_4KEY.pt", &pattern),
            ("Song\\test\\SND\\test_ORG_HD_8KEY.pt", &pattern),
            ("Song\\test\\BGA\\Test_Org.vcq", timeline),
        ]);
        charts.unwrap().iter().map(|chart| chart.background.is_some()).collect::<Vec<_>>()
    };

    assert_eq!(has_background(&timeline), [true, true]);
    assert_eq!(has_background(&timeline[..87]), [false, false]);
}

#[test]
fn plays_the_movie_from_the_first_note_of_the_music_on() {
    let pattern = pattern(&[(3, note(0, 2, 127, 64, 6)), (22, note(192, 1, 127, 64, 6)), (4, note(96, 1, 127, 64, 6))]);
    // Two seconds long.
    let clip = clip(&["", "#MOVIE#"], &[(&[], &[]), (&[("white.jpg", [-1; 4], 0)], &[VALUES])]);
    // Three seconds long, and as wide as high.
    let movie = include_bytes!("../../animation/tests/videos/bink.bik");
    let files = [
        ("Song\\test\\SND\\test_org_hd_8key.pt", &pattern[..]),
        ("Song\\test\\SND\\kick.ogg", KICK),
        ("Song\\test\\SND\\snare.ogg", SNARE),
        ("Song\\test\\BGA\\test_ORG.vci", &clip),
        ("Song\\test\\BGA\\test_org.bik", movie),
    ];

    let background = load_files(&files).unwrap()[0].background.clone().unwrap();
    assert_eq!([0.9, 1.1, 3.9, 4.1].map(|time| background.quads_at(time).len()), [0, 1, 1, 0]);

    // The square on the stage of 4:3 is for a movie of 4:3.
    let corners = background.quads_at(1.1)[0].corners;
    let size = corners[1].position - corners[3].position;
    assert!((size.abs() - Vec2::new(100.0, 100.0 * 4.0 / 3.0)).length() < 0.01, "{size}");

    assert!(load_files(&files[..4]).unwrap()[0].background.is_none());
}

#[test]
fn scans_without_the_sounds() {
    let pattern = pattern(&[(3, note(0, 1, 127, 64, 6)), (4, note(48, 1, 127, 64, 6))]);
    let files = directory(&[("Song\\test\\SND\\Test_ORG_HD_8KEY.pt", &pattern)]);
    let [path] = &pattern_files(&files)[..] else { panic!("one pattern") };

    let info = scan(&files, path).unwrap();
    assert_eq!((info.title.as_str(), info.name.as_str(), info.lane_count), ("Test", "8KEY HD", 8));
    assert_eq!((info.note_count, info.bpm), (Some(2), 120.0));
    assert!(matches!(load(&files, path), Err(Error::File(ryg_vfs::Error::Missing(path))) if path.as_str() == "Song/test/SND/Kick.ogg"));
}
