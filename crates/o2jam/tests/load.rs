use std::{iter, sync::Arc};

use ryg_chart::{Beat, BgmAction, Chart, ChartInfo, Sound};
use ryg_o2jam::{Difficulty, Error, HEADER_SIZE, sound_file};
use ryg_vfs::Vfs;

const TAP: u8 = 0;
const HOLD_START: u8 = 2;
const HOLD_END: u8 = 3;
const BACKGROUND_TAP: u8 = 4;

fn note(reference: u16, volume_pan: u8, kind: u8) -> [u8; 4] {
    let [low, high] = reference.to_le_bytes();
    [low, high, volume_pan, kind]
}

fn block(measure: u32, channel: u16, cells: &[[u8; 4]]) -> Vec<u8> {
    let header = [&measure.to_le_bytes()[..], &channel.to_le_bytes(), &(cells.len() as u16).to_le_bytes()].concat();
    [header, cells.concat()].concat()
}

/// A note file at 120 bpm whose three difficulties, of the levels 3, 12 and 140, share the given blocks.
fn ojn(title: &[u8], artist: &[u8], blocks: &[Vec<u8>]) -> Vec<u8> {
    let mut file = vec![0; HEADER_SIZE];
    let mut put = |offset: usize, bytes: &[u8]| file[offset..][..bytes.len()].copy_from_slice(bytes);
    put(4, b"ojn\0");
    put(16, &120f32.to_le_bytes());
    put(20, &[3, 0, 12, 0, 140, 0]);
    put(108, title);
    put(172, artist);
    put(236, b"song.ojm");
    for difficulty in 0..3 {
        put(64 + difficulty * 4, &(blocks.len() as u32).to_le_bytes());
        put(284 + difficulty * 4, &(HEADER_SIZE as u32).to_le_bytes());
    }
    file.extend(blocks.concat());
    file
}

const KEY: u32 = 1;
const BACKGROUND: u32 = 0x8000_0000;

/// Samples are `(kind, index, data)`.
fn m30(samples: &[(u32, u16, &[u8])]) -> Vec<u8> {
    let mut file = b"M30\0".to_vec();
    for field in [0x30000, 16, samples.len() as u32, 28, 0, 0] {
        file.extend(field.to_le_bytes());
    }
    for (kind, index, data) in samples {
        file.extend([0; 32]);
        file.extend((data.len() as u32).to_le_bytes());
        file.extend([5, 0, 2, 0]);
        file.extend(kind.to_le_bytes());
        file.extend(index.to_le_bytes());
        file.extend([0; 6]);
        let masked = data.len() / 4 * 4;
        file.extend(iter::zip(&data[..masked], b"nami".iter().cycle()).map(|(byte, mask)| byte ^ mask));
        file.extend(&data[masked..]);
    }
    file
}

/// The key sounds are 16-bit mono PCM at 22050 Hz.
fn omc(signature: &[u8; 4], key_sounds: &[&[u8]], tracks: &[&[u8]]) -> Vec<u8> {
    let mut pcm = Vec::new();
    for data in key_sounds {
        pcm.extend([0; 32]);
        pcm.extend(PCM_FORMAT);
        pcm.extend([0; 4]);
        pcm.extend((data.len() as u32).to_le_bytes());
        pcm.extend(*data);
    }
    let mut file = signature.to_vec();
    file.extend([0; 4]);
    file.extend(20u32.to_le_bytes());
    file.extend((20 + pcm.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(pcm);
    for data in tracks {
        file.extend([0; 32]);
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(*data);
    }
    file
}

const PCM_FORMAT: [u8; 16] = [1, 0, 1, 0, 0x22, 0x56, 0, 0, 0x44, 0xac, 0, 0, 2, 0, 16, 0];

const CHART: &str = "song.ojn";

fn directory(ojn: &[u8], ojm: &[u8]) -> Vfs {
    let mut files = Vfs::default();
    files.insert(CHART.into(), Arc::<[u8]>::from(ojn));
    files.insert("Song.OJM".into(), Arc::<[u8]>::from(ojm));
    files
}

fn load(ojn: &[u8], ojm: &[u8]) -> Result<Vec<Chart>, Error> {
    let files = directory(ojn, ojm);
    let charts = Difficulty::ALL.map(|difficulty| ryg_o2jam::load(&files, &CHART.into(), difficulty));

    charts.into_iter().collect()
}

fn load_with(ojn: &[u8], ojm: Vec<u8>) -> Vec<Chart> {
    load(ojn, &ojm).unwrap()
}

/// `(content, volume, pan)`.
fn heard(chart: &Chart, sound: Sound) -> (&[u8], f32, f32) {
    let Sound::Sample { id, volume, pan, .. } = sound else {
        panic!("not a sample")
    };
    (&chart.samples[&id], volume, pan)
}

fn background(chart: &Chart) -> Vec<(f64, &[u8], f32, f32)> {
    chart
        .bgm
        .iter()
        .map(|event| {
            let BgmAction::Play(sound) = event.action else { panic!("not a sound") };
            let (content, volume, pan) = heard(chart, sound);
            (event.beat.0, content, volume, pan)
        })
        .collect()
}

#[test]
fn places_notes_and_sounds_by_measure() {
    let ojn = ojn(
        b"Title",
        b"Artist",
        &[
            block(0, 2, &[note(1, 0, TAP), note(0, 0, TAP), note(2, 0x84, TAP), note(0, 0, TAP)]),
            block(0, 8, &[note(9, 0, TAP)]),
            // The measure is cut to three quarters, but positions in it still count from a full one.
            block(1, 0, &[0.75f32.to_le_bytes()]),
            block(1, 1, &[0f32.to_le_bytes(), 240f32.to_le_bytes()]),
            block(1, 9, &[note(0, 0, TAP), note(1, 0xf0, BACKGROUND_TAP)]),
            block(2, 9, &[note(1, 0, HOLD_START), note(1, 0, HOLD_END)]),
        ],
    );
    let charts = load_with(&ojn, m30(&[(KEY, 0, b"first key"), (KEY, 1, b"second key"), (BACKGROUND, 0, b"track")]));

    assert_eq!(
        charts.iter().map(|chart| chart.name.as_str()).collect::<Vec<_>>(),
        ["Easy 3", "Normal 12", "Hard 140"]
    );
    let chart = &charts[2];
    assert_eq!((chart.title.as_str(), chart.artist.as_str(), chart.lane_count), ("Title", "Artist", 7));
    assert_eq!(chart.bar_lines, [Beat(0.0), Beat(4.0), Beat(7.0)]);
    assert_eq!(chart.timing.time_at(Beat(7.0)), 3.25);

    let notes: Vec<_> = chart
        .notes
        .iter()
        .map(|note| (note.lane, note.beat.0, note.sound.map(|sound| heard(chart, sound))))
        .collect();
    let first_key: &[u8] = b"first key";
    let second_key: &[u8] = b"second key";
    assert_eq!(
        notes,
        [
            (0, 0.0, Some((first_key, 1.0, 0.0))),
            (6, 0.0, None),
            (0, 2.0, Some((second_key, 0.5, -0.5)))
        ]
    );
    assert_eq!(background(chart), [(6.0, &b"track"[..], 0.9375, 0.0), (7.0, first_key, 1.0, 0.0)]);
}

#[test]
fn scans_what_a_song_list_shows_from_the_header() {
    let ojn = ojn(b"Title", b"Artist", &[block(0, 2, &[note(1, 0, TAP)])]);

    let scan = |ojn: &[u8]| -> Result<Vec<_>, _> {
        let files = directory(ojn, b"");
        let infos = Difficulty::ALL.map(|difficulty| ryg_o2jam::scan(&files, &CHART.into(), difficulty));
        infos.into_iter().collect()
    };
    let shown = |info: ChartInfo| (info.title, info.artist, info.name, info.lane_count, info.bpm);
    let scanned: Vec<_> = scan(&ojn[..HEADER_SIZE]).unwrap().into_iter().map(shown).collect();
    let expected = ["Easy 3", "Normal 12", "Hard 140"].map(|name| ("Title".to_owned(), "Artist".to_owned(), name.to_owned(), 7, 120.0));
    assert_eq!(scanned, expected);
    let loaded: Vec<_> = load_with(&ojn, m30(&[])).iter().map(|chart| shown(chart.info())).collect();
    assert_eq!(loaded, expected);
    assert!(matches!(scan(&ojn[..HEADER_SIZE - 1]), Err(Error::Truncated(_))));
}

#[test]
fn takes_the_cover_out_of_the_note_file() {
    let cover = |ojn: &[u8]| ryg_o2jam::cover(&directory(ojn, b""), &CHART.into());
    let mut file = ojn(b"", b"", &[]);
    assert_eq!(cover(&file).unwrap(), None);

    file.extend(b"picture, thumbnail");
    file[268..][..4].copy_from_slice(&7u32.to_le_bytes());
    file[296..][..4].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
    assert_eq!(cover(&file).unwrap().as_deref(), Some(&b"picture"[..]));

    file.truncate(HEADER_SIZE + 6);
    assert!(matches!(cover(&file), Err(Error::Truncated("OJN"))));
}

#[test]
fn pairs_holds_and_repairs_broken_ones() {
    let ojn = ojn(
        b"",
        b"",
        &[
            // Stray end, hold over a tap, two starts in a row, start without an end.
            block(
                0,
                4,
                &[note(1, 0, HOLD_END), note(1, 0, HOLD_START), note(1, 0, TAP), note(1, 0, HOLD_END)],
            ),
            block(
                1,
                4,
                &[
                    note(1, 0, HOLD_START),
                    note(1, 0, HOLD_START),
                    note(1, 0, HOLD_END),
                    note(1, 0, HOLD_START),
                ],
            ),
            block(2, 4, &[note(1, 0, TAP)]),
        ],
    );
    let chart = &load_with(&ojn, m30(&[(KEY, 0, b"key")]))[0];

    let notes: Vec<_> = chart
        .notes
        .iter()
        .map(|note| (note.lane, note.beat.0, note.hold_end.map(|end| end.0)))
        .collect();
    assert_eq!(
        notes,
        [(2, 1.0, Some(3.0)), (2, 4.0, None), (2, 5.0, Some(6.0)), (2, 7.0, None), (2, 8.0, None)]
    );
    assert_eq!(background(chart), [(2.0, &b"key"[..], 1.0, 0.0)]);
}

#[test]
fn wraps_pcm_and_keeps_slot_numbers() {
    let ojn = ojn(b"", b"", &[block(0, 9, &[note(2, 0, TAP), note(1, 0, TAP), note(1, 0, BACKGROUND_TAP)])]);
    let chart = &load_with(&ojn, omc(b"OJM\0", &[b"", b"pcm data"], &[b"track"]))[0];

    let wav = [&b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0"[..], &PCM_FORMAT, b"data\x08\0\0\0pcm data"].concat();
    let beats = background(chart);
    assert_eq!(beats, [(0.0, &wav[..], 1.0, 0.0), (4.0 * 2.0 / 3.0, b"track", 1.0, 0.0)]);
}

#[test]
fn decrypts_pcm_across_samples() {
    // 17 one-byte blocks for the remainder 0, whose order starts 16, 14, 2, 9.
    let mut shuffled = [0u8; 17];
    shuffled[..4].copy_from_slice(&[0x10, 0x0e, 0x02, 0x09]);
    let ojn = ojn(b"", b"", &[block(0, 9, &[note(1, 0, TAP), note(2, 0, TAP)])]);
    let chart = &load_with(&ojn, omc(b"OMC\0", &[&shuffled, &[0; 2]], &[]))[0];

    // Unshuffled, the bytes at 2, 9, 14 and 16 are set. The first eight bytes are inverted by the initial key and the later ones, keyed by the zero
    // bytes at 7 and 15, are not. The second sample continues the group that the last byte of the first one began.
    let mut plain = [0u8; 17];
    plain[..8].fill(0xff);
    (plain[2], plain[9], plain[14], plain[16]) = (!0x02, 0x09, 0x0e, 0x10);
    let sounds = background(chart);
    assert_eq!(sounds[0].1[44..], plain);
    assert_eq!(sounds[1].1[44..], [0, 0]);
}

#[test]
fn detects_code_page_of_header_strings() {
    let decode = |title: &[u8], artist: &[u8]| {
        let chart = load_with(&ojn(title, artist, &[]), m30(&[])).remove(0);
        (chart.title, chart.artist)
    };

    let korean = decode(b"\xc7\xcf\xb4\xc3\xc0\xc7 \xbc\xd2\xb8\xae", b"");
    assert_eq!(korean, ("하늘의 소리".to_owned(), String::new()));
    // Japanese in the Korean code page.
    let japanese = decode(b"\xf9\xbe\xf0\xae\xaa\xea", b"");
    assert_eq!(japanese, ("夏祭り".to_owned(), String::new()));
    let chinese = decode(b"\xcd\xaf\xbb\xb0", b"\xb9\xe2\xc1\xbc");
    assert_eq!(chinese, ("童话".to_owned(), "光良".to_owned()));
}

#[test]
fn names_its_sound_file() {
    let files = directory(&ojn(b"", b"", &[]), b"");

    assert_eq!(sound_file(&files, &CHART.into()).unwrap().as_str(), "song.ojm");
}

#[test]
fn rejects_malformed_files() {
    let valid = ojn(b"", b"", &[block(0, 2, &[note(1, 0, TAP)])]);
    let sounds = m30(&[]);

    assert!(matches!(load(&valid[..HEADER_SIZE - 1], &sounds), Err(Error::Truncated(_))));
    assert!(matches!(load(&valid[..valid.len() - 1], &sounds), Err(Error::Truncated(_))));
    assert!(matches!(
        load(&ojn(b"", b"", &[block(u32::MAX, 2, &[])]), &sounds),
        Err(Error::InvalidMeasure(u32::MAX))
    ));
    assert!(matches!(
        load(&ojn(b"", b"", &[block(0, 1, &[(-1f32).to_le_bytes()])]), &sounds),
        Err(Error::InvalidTempo(-1.0))
    ));

    let mut oversized = m30(&[(KEY, 0, b"key")]);
    oversized[60..64].fill(0xff);
    assert!(matches!(load(&valid, &oversized), Err(Error::Truncated(_))));
}
