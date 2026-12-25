use std::{io::Cursor, sync::Arc};

use image::{ImageFormat, RgbImage};
use ryg_animation::{Animation, ImageData, Quad};
use ryg_bms::{Error, load, media_files, stage_file};
use ryg_chart::{Beat, BgmAction, Chart, SampleId, Sound};
use ryg_vfs::{FilePath, Vfs};

/// Loads a chart whose directory has the files `a.wav`, `b.ogg` and `drum/c.wav`, each containing its own name.
fn load_chart(data: impl AsRef<[u8]>) -> Chart {
    let mut files = directory(data.as_ref());
    for name in ["a.wav", "b.ogg", "drum/c.wav"] {
        files.insert(name.into(), Arc::<[u8]>::from(name.as_bytes()));
    }

    load(&files, &CHART.into()).unwrap()
}

const CHART: &str = "chart.bms";

/// A directory with nothing but the chart.
fn directory(chart: &[u8]) -> Vfs {
    let mut files = Vfs::default();
    files.insert(CHART.into(), Arc::<[u8]>::from(chart));
    files
}

/// `(lane, beat, hold end)`
fn notes(chart: &Chart) -> Vec<(u8, f64, Option<f64>)> {
    chart
        .notes
        .iter()
        .map(|note| (note.lane, note.beat.0, note.hold_end.map(|end| end.0)))
        .collect()
}

fn sample<'a>(chart: &'a Chart, sound: &Sound) -> &'a [u8] {
    let Sound::Sample { id, .. } = sound else {
        panic!("not a sample");
    };

    &chart.samples[id]
}

/// `(beat, sample content)`
fn bgm(chart: &Chart) -> Vec<(f64, &[u8])> {
    let events = chart.bgm.iter().map(|event| match &event.action {
        BgmAction::Play(sound) => (event.beat.0, sample(chart, sound)),
        BgmAction::Midi { .. } => panic!("not a sample"),
    });

    events.collect()
}

#[test]
fn converts_header_measures_and_sounds() {
    let chart = load_chart(
        "\
#TITLE Song\r\n#SUBTITLE [7KEYS]\r\n#ARTIST Someone\r\n#DIFFICULTY 4\r\n#PLAYLEVEL 12\r\n#VOLWAV 50\r\n
#WAV01 a.wav\r\n#WAV02 b.wav\r\n#wavzz drum\\c.wav\r\n#WAV03 missing.wav\r\n#WAV04 a.wav\r\n
#00001:01\r\n#00001:02\r\n#00102:0.75\r\n#00116:0001\r\n#00118:zz\r\n#00211:03040000\r\n#00213:01000100\r\n#00213:0002",
    );

    assert_eq!(
        (chart.title.as_str(), chart.artist.as_str(), chart.name.as_str()),
        ("Song", "Someone", "7KEYS ANOTHER 12")
    );
    assert_eq!(chart.lane_count, 8);
    assert_eq!(chart.bar_lines, [Beat(0.0), Beat(4.0), Beat(7.0), Beat(11.0)]);
    assert_eq!(bgm(&chart), [(0.0, b"a.wav".as_slice()), (0.0, b"b.ogg")]);

    // The scratch is lane 0. The second line of channel 13 replaces the object at the middle of the measure.
    let expected = [(6, 4.0), (0, 5.5), (1, 7.0), (3, 7.0), (1, 8.0), (3, 9.0)];
    assert_eq!(notes(&chart), expected.map(|(lane, beat)| (lane, beat, None)));
    let sounds: Vec<_> = chart
        .notes
        .iter()
        .map(|note| note.sound.as_ref().map(|sound| sample(&chart, sound)))
        .collect();
    let expected: [Option<&[u8]>; 6] = [Some(b"drum/c.wav"), Some(b"a.wav"), None, Some(b"a.wav"), Some(b"a.wav"), Some(b"b.ogg")];
    assert_eq!(sounds, expected);

    let Some(Sound::Sample { id, volume, .. }) = chart.notes[4].sound else {
        panic!("no sound");
    };
    assert_eq!(volume, 0.5);
    // Two definitions of one file are separate voices of the same data.
    let Some(Sound::Sample { id: other_id, .. }) = chart.notes[3].sound else {
        panic!("no sound");
    };
    assert_ne!(id, other_id);
    assert!(Arc::ptr_eq(&chart.samples[&id], &chart.samples[&other_id]));
}

#[test]
fn converts_tempo_changes_and_stops() {
    // Definitions may follow their use, and stops are not scaled by the measure length.
    let chart = load_chart("#BPM 120\n#00103:0078\n#00108:0001\n#00109:0002\n#00202:0.5\n#00203:F0\n#00301:01\n#BPM01 60.0\n#STOP02 96\n");

    assert_eq!(chart.timing.time_at(Beat(4.0)), 2.0);
    // Channel 08 wins over channel 03 at beat 6, then the stop lasts 2 beats at the new 60 bpm.
    assert_eq!(chart.timing.time_at(Beat(6.0)), 3.0);
    assert_eq!(chart.timing.time_at(Beat(8.0)), 7.0);
    assert_eq!(chart.timing.time_at(Beat(10.0)), 7.5);
}

#[test]
fn converts_both_long_note_notations() {
    let chart = load_chart(
        "\
#WAV01 a.wav\n#WAV02 b.wav\n#LNOBJ ZZ\n
#00011:01ZZ02ZZ\n#00012:ZZ010000\n
#00054:01\n#00154:01\n#00014:00020000\n#00114:00020000\n
#00055:00000001\n",
    );

    let expected = [
        (1, 0.0, Some(1.0)),
        (4, 0.0, Some(4.0)),
        (2, 1.0, None),
        (1, 2.0, Some(3.0)),
        // A long note without an end.
        (5, 3.0, None),
        (4, 5.0, None),
    ];
    assert_eq!(notes(&chart), expected);
    // The note inside the long note of the same key.
    assert_eq!(bgm(&chart), [(1.0, b"b.ogg".as_slice())]);
}

#[test]
fn chooses_lanes_by_channels_in_use() {
    let lanes = |channels: &[&str]| {
        let chart = load_chart(channels.iter().map(|channel| format!("#000{channel}:01\n")).collect::<String>());
        (chart.lane_count, chart.notes.iter().map(|note| note.lane).collect::<Vec<_>>())
    };

    assert_eq!(lanes(&["11", "15", "16"]), (6, vec![1, 5, 0]));
    assert_eq!(lanes(&["11", "59", "17"]), (8, vec![1, 7]));
    assert_eq!(lanes(&["15", "22", "25"]), (9, vec![4, 5, 8]));
    assert_eq!(lanes(&["15", "21", "26"]), (12, vec![5, 6, 11]));
    assert_eq!(lanes(&["11", "18", "21", "66"]), (16, vec![1, 6, 8, 15]));
}

#[test]
fn resolves_random_to_the_first_branch() {
    let chart = load_chart(
        "\
#RANDOM 3\n#00011:01\n#IF 2\n#00012:01\n#ELSE\n#00012:0001\n#ENDIF\n
#IF 1\n  #RANDOM 2\n  #IF 1\n#00013:01\n  #ENDIF\n  #IF 2\n#00013:0001\n  #ENDIF\n#ENDIF\n
#IF 3\n#RANDOM 2\n#IF 1\n#00014:01\n#ENDIF\n#ENDRANDOM\n#00014:01\n#ENDIF\n#ENDRANDOM\n
#SETRANDOM 2\n#IF 1\n#00015:01\n#IF 2\n#00015:0001\n#ENDIF\n#00016:01\n",
    );

    let expected = [(1, 0.0), (3, 0.0), (0, 0.0), (2, 2.0), (5, 2.0)];
    assert_eq!(notes(&chart), expected.map(|(lane, beat)| (lane, beat, None)));
}

#[test]
fn detects_text_encoding() {
    let title = |bytes: &[u8]| load_chart([b"#TITLE ", bytes, b"\n#00011:01"].concat()).title;

    assert_eq!(title("音楽 ♡".as_bytes()), "音楽 ♡");
    assert_eq!(title(b"\x89\xb9\x8ay"), "音楽");
    assert_eq!(title(b"\xc0\xce\xc7\xfc"), "인형");
    // Half-width katakana, which is valid as EUC-KR too.
    assert_eq!(title(b"\xb1\xba\xb0\xc3"), "ｱｺｰﾃ");
}

#[test]
fn separates_indexes_by_case_in_base_62() {
    let chart = load_chart("#WAVaa a.wav\n#WAVAA b.wav\n#00001:aaAA\n#BASE 62\n");

    assert_eq!(bgm(&chart), [(0.0, b"a.wav".as_slice()), (2.0, b"b.ogg")]);
}

#[test]
fn separates_the_chart_from_the_song_in_titles() {
    for (title, song, name) in [
        ("舞姫 ～buki～　[5key hard]", "舞姫 ～buki～", "5key hard"),
        ("Hour (soon! mix)　[7key ANOTHER LN]", "Hour (soon! mix)", "7key ANOTHER LN"),
        ("Song -Hyper-", "Song", "Hyper"),
        ("Song (another mix)", "Song (another mix)", ""),
        ("[Another]", "[Another]", ""),
    ] {
        let chart = load_chart(format!("#TITLE {title}\n#00011:01"));

        assert_eq!((chart.title.as_str(), chart.name.as_str()), (song, name));
    }
}

#[test]
fn names_the_files_it_refers_to() {
    let files = directory(
        b"\
#STAGEFILE image\\title.bmp\n#WAV01 drum\\a.WAV\n#WAV02 b\n
#BMP00 miss.jpg\n#BMP01 video.wmv\n#BMP02 not used.bmp\n#00004:01\n",
    );
    let paths = |paths: Vec<FilePath>| paths.iter().map(FilePath::to_string).collect::<Vec<_>>().join(" ");

    let mut media: Vec<_> = media_files(&files, &CHART.into()).unwrap().into_iter().map(paths).collect();
    media.sort();
    assert_eq!(
        media,
        [
            "b b.wav b.ogg b.mp3 b.flac",
            "drum/a.WAV drum/a.wav drum/a.ogg drum/a.mp3 drum/a.flac",
            "miss.jpg miss.mpg miss.mpeg miss.m1v miss.m2v miss.jpg miss.jpeg miss.bmp miss.png",
            "video.mpg video.mpeg video.m1v video.m2v video.jpg video.jpeg video.bmp video.png",
        ]
    );
    let picture = stage_file(&files, &CHART.into()).unwrap();
    assert_eq!(
        picture.map(paths).as_deref(),
        Some("image/title.bmp image/title.jpg image/title.jpeg image/title.bmp image/title.png")
    );
    assert!(stage_file(&directory(b"#TITLE Song"), &CHART.into()).unwrap().is_none());
}

/// Loads a chart in which a beat takes half a second, next to pictures of 100 by 50, 256 by 256 and 640 by 480 pixels.
fn load_animation(commands: &str) -> Option<Arc<Animation>> {
    let mut files = directory(format!("#BPM 120\n#00011:01\n{commands}").as_bytes());
    for (name, width, height) in [("small.png", 100, 50), ("canvas.bmp", 256, 256), ("large.bmp", 640, 480)] {
        let mut file = Cursor::new(Vec::new());
        RgbImage::new(width, height)
            .write_to(&mut file, ImageFormat::from_path(name).unwrap())
            .unwrap();
        files.insert(name.into(), Arc::<[u8]>::from(file.into_inner()));
    }

    load(&files, &CHART.into()).unwrap().background
}

/// Top left and bottom right corner of each quad.
fn areas(quads: &[Quad]) -> Vec<[[f32; 2]; 2]> {
    let areas = quads
        .iter()
        .map(|quad| [quad.corners[0], quad.corners[2]].map(|corner| corner.position.to_array()));

    areas.collect()
}

const WHOLE: [[f32; 2]; 2] = [[0.0; 2], [256.0; 2]];
/// Centred at the top.
const SMALL: [[f32; 2]; 2] = [[78.0, 0.0], [178.0, 50.0]];

#[test]
fn shows_pictures_on_two_layers() {
    let animation = load_animation(
        "\
#BMP01 canvas.png\n#BMP02 small.avi\n#BMP03 missing.bmp\n
#00004:00010203\n#00007:00000002\n#00107:01\n",
    )
    .unwrap();

    assert_eq!(animation.stage.to_array(), [256.0; 2]);
    let shown = [0.4, 0.6, 1.1, 1.6, 2.1].map(|time| areas(&animation.quads_at(time)));
    assert_eq!(shown, [vec![], vec![WHOLE], vec![SMALL], vec![SMALL], vec![WHOLE]]);
    // The same picture is there twice, as only the layer has transparent parts.
    let is_black_transparent = |time| match &animation.images[animation.quads_at(time)[0].image.unwrap().0] {
        ImageData::Still(file) => file.is_black_transparent,
        ImageData::Video { .. } => panic!("not a picture"),
    };
    assert_eq!([0.6, 1.1, 1.6, 2.1].map(is_black_transparent), [false, false, true, true]);
}

#[test]
fn fits_all_pictures_into_the_largest() {
    let animation = load_animation("#BMP01 large.bmp\n#BMP02 small.png\n#00004:0102\n").unwrap();

    assert_eq!(animation.stage.to_array(), [640.0, 480.0]);
    assert_eq!(areas(&animation.quads_at(0.1)), [[[0.0; 2], [640.0, 480.0]]]);
    // The canvas of the small one is as high as the stage.
    assert_eq!(areas(&animation.quads_at(1.1)), [[[226.25, 0.0], [413.75, 93.75]]]);
}

#[test]
fn plays_videos_from_their_objects_on() {
    let mut files = directory(b"#BPM 120\n#00011:01\n#BMP01 video.wmv\n#00004:01\n#00104:01\n#00107:01\n");
    // Three seconds long.
    let video = include_bytes!("../../animation/tests/videos/mpeg1.mpg");
    files.insert("video.mpg".into(), Arc::<[u8]>::from(video.as_slice()));

    let animation = load(&files, &CHART.into()).unwrap().background.unwrap();

    assert_eq!(animation.stage.to_array(), [16.0; 2]);
    let starts = |time| {
        let start = |quad: &Quad| match animation.images[quad.image.unwrap().0] {
            ImageData::Video { start, .. } => start,
            ImageData::Still(_) => panic!("not a video"),
        };
        animation.quads_at(time).iter().map(start).collect::<Vec<_>>()
    };
    assert_eq!(
        [0.0, 1.9, 2.0, 4.9, 5.1].map(starts),
        [vec![0.0], vec![0.0], vec![2.0; 2], vec![2.0; 2], vec![]]
    );
}

#[test]
fn has_pictures_for_misses() {
    let pictures = "#BMP01 canvas.bmp\n#BMP02 small.png\n#00004:01\n#00006:00010002\n";
    let animation = load_animation(pictures).unwrap();
    let shown = [0.4, 0.6, 1.6].map(|time| areas(&animation.cutaway_at(time)));
    assert_eq!(shown, [vec![], vec![WHOLE], vec![SMALL]]);

    let with_default = load_animation(&format!("#BMP00 small.png\n{pictures}")).unwrap();
    let shown = [-0.1, 0.4, 0.6].map(|time| areas(&with_default.cutaway_at(time)));
    assert_eq!(shown, [vec![SMALL], vec![SMALL], vec![WHOLE]]);
}

#[test]
fn has_no_animation_without_pictures() {
    for commands in ["", "#BMP00 small.png\n", "#BMP00 small.png\n#BMP01 missing.mpg\n#00004:01\n"] {
        assert!(load_animation(commands).is_none(), "{commands}");
    }
}

#[test]
fn reports_unusable_input() {
    let load = |data: &[u8]| load(&directory(data), &CHART.into());

    assert!(matches!(load(b"\x00\xff#:#1:\n#001"), Err(Error::NoObjects)));
    assert!(matches!(load(b"#LNTYPE 2\n#00051:0101"), Err(Error::UnsupportedLongNotes)));

    let silent = load("#WAV01 a.wav\n#00011:0音1\n#000é:01\n#É é".as_bytes()).unwrap();
    assert!(silent.samples.is_empty());
    assert!(!silent.samples.contains_key(&SampleId(0)));
}
