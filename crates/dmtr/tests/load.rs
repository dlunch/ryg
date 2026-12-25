use std::io::{Cursor, ErrorKind};

use ryg_chart::{Beat, BgmAction, Chart, ChartInfo, Sound, VoiceId};
use ryg_dmtr::{Error, load, scan};

#[expect(dead_code)]
#[path = "../src/keys.rs"]
mod keys;

use keys::{HEADER_MASK, MODULI, USB_KEY};

const FIRST_KEY: usize = 12;
/// Undo the exponents of the keys from `FIRST_KEY` on.
const INVERSE_EXPONENTS: [u64; 3] = [6707115854142817, 1676789355366145, 6707300202228169];

/// Data that starts at a position with this remainder is encrypted with the keys from `FIRST_KEY` on.
const FIRST_ENTRY: usize = 256 + FIRST_KEY - ENTRY_HEADER_SIZE;
const ENTRY_HEADER_SIZE: usize = 156;

fn encrypt(plain: &[u8; 12]) -> Vec<u8> {
    let mut words = Vec::new();
    for (index, word) in plain.as_chunks().0.iter().enumerate() {
        let modulus = u128::from(MODULI[FIRST_KEY + index]);
        let mut block = 1;
        for bit in (0..u64::BITS).rev() {
            block = block * block % modulus;
            if INVERSE_EXPONENTS[index] >> bit & 1 != 0 {
                block = block * u128::from(u32::from_le_bytes(*word)) % modulus;
            }
        }
        words.extend([block as u32, (block >> 32) as u32]);
    }
    words[0] ^= 24 ^ 0x9898_9898;
    words[4] ^= words[0];
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

/// Content as an LZO1X stream of one literal run, which has to be longer than 18 bytes.
fn compress(content: &[u8]) -> Vec<u8> {
    let length = content.len() - 19;
    let run = [vec![0; 1 + length / 255], vec![(length % 255) as u8 + 1]].concat();
    [&run, content, &[0x11, 0, 0]].concat()
}

fn pak(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut file = vec![0; FIRST_ENTRY];
    for (index, (path, content)) in entries.iter().enumerate() {
        let data_offset = file.len() + ENTRY_HEADER_SIZE;
        let compressed = compress(content);
        let data = if data_offset % 256 == FIRST_KEY {
            let (head, rest) = compressed.split_first_chunk().unwrap();
            [&[0, 24, 0, 0, 0, 0, 12, 0], encrypt(head).as_slice(), rest].concat()
        } else {
            [&[0; 8], compressed.as_slice()].concat()
        };

        let mut header = [0; ENTRY_HEADER_SIZE];
        header[..4].copy_from_slice(&(data.len() as u32).to_le_bytes());
        header[4..8].copy_from_slice(&(content.len() as u32).to_le_bytes());
        header[16..][..path.len()].copy_from_slice(path.as_bytes());
        header[144..148].copy_from_slice(&crc32fast::hash(content).to_le_bytes());
        header[152..].copy_from_slice(&(data_offset as u32).to_le_bytes());
        let first_mask = entries.len() - index;
        let id = 1000 + index as u64;
        let usb_mask = USB_KEY[id as usize % USB_KEY.len()];
        for (dword, byte) in header.iter_mut().step_by(4).enumerate() {
            *byte ^= usb_mask ^ HEADER_MASK[(first_mask + dword * 4) % 256];
        }
        // The byte of the USB key is selected by the id as stored.
        header[8..16].copy_from_slice(&id.to_le_bytes());
        file.extend(header);
        file.extend(data);
    }

    let [a, b, c, d] = (file.len() as u32).to_le_bytes();
    file[..12].copy_from_slice(&[b'X', b'I', b'P', b'3', a, 0, b, 0, c, 24, 0, d]);
    let mut directory = [0; 12];
    directory[2..6].copy_from_slice(&(FIRST_ENTRY as u32).to_le_bytes());
    directory[6..10].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    file.extend(encrypt(&directory));
    file
}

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

/// Opens the first of `files` with the others next to it.
fn load_files(files: &[(&str, &[u8])]) -> Result<Vec<Chart>, Error> {
    let ((opened, content), others) = files.split_first().unwrap();
    load(opened, content, &|name| {
        assert!(!name.eq_ignore_ascii_case(opened), "{name} is already open");
        let file = others.iter().find(|(other, _)| name.eq_ignore_ascii_case(other));
        file.map(|(_, content)| content.to_vec()).ok_or_else(|| ErrorKind::NotFound.into())
    })
}

/// Loads a pak with the given patterns and both sounds.
fn load_patterns(patterns: &[(&str, &[u8])]) -> Vec<Chart> {
    let sounds = [("Song\\test\\SND\\kick.OGG", KICK), ("Song\\test\\SND\\Snare.ogg", SNARE)];
    load_files(&[("Song_test.pak", &pak(&[patterns, &sounds].concat()))]).unwrap()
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
fn merges_patches_from_any_pak_of_the_song() {
    let old = pattern(&[(3, note(0, 1, 127, 64, 6))]);
    let new = pattern(&[(3, note(0, 1, 127, 64, 6)), (4, note(48, 2, 127, 64, 6))]);
    let base = pak(&[
        ("Song\\test\\SND\\test_ORG_NM_4KEY.pt", &old),
        ("Song\\test\\SND\\test_ORG_HD_4KEY.pt", &old),
        ("Song\\test\\SND\\kick.ogg", KICK),
        ("Song\\test\\SND\\snare.ogg", b"replaced by the second patch"),
    ]);
    let first = pak(&[("song\\TEST\\snd\\test_org_nm_4key.pt", &new), ("Song\\test\\SND\\snare.ogg", KICK)]);
    let second = pak(&[("Song\\test\\SND\\snare.ogg", SNARE)]);
    let unrelated = b"not reached, as the third patch is missing";
    let mut files: [(&str, &[u8]); 4] = [
        ("SONG_test.PAK", &base),
        ("Song_test_0001.pak", &first),
        ("Song_test_0002.pak", &second),
        ("Song_test_0004.pak", unrelated),
    ];

    for opened in 0..3 {
        files.swap(0, opened);
        let charts = load_files(&files).unwrap();
        files.swap(0, opened);

        let notes: Vec<_> = charts.iter().map(|chart| (chart.name.as_str(), placed(chart).len())).collect();
        assert_eq!(notes, [("4KEY NM", 2), ("4KEY HD", 1)]);
        assert_eq!(heard(&charts[0], charts[0].notes[1].sound.unwrap()).0, SNARE);
    }

    let without_base = load_files(&[files[1]]);
    assert!(matches!(without_base, Err(Error::Read { name, .. }) if name == "Song_test.pak"));
    let unreadable_patch = load("Song_test.pak", &base, &|_| Err(ErrorKind::PermissionDenied.into()));
    assert!(matches!(unreadable_patch, Err(Error::Read { name, .. }) if name == "Song_test_0001.pak"));
}

#[test]
fn scans_what_a_song_list_shows_without_the_sounds() {
    let old = pattern(&[(3, note(0, 1, 127, 64, 6))]);
    let new = pattern(&[(3, note(0, 1, 127, 64, 6)), (3, note(0, 1, 127, 64, 6)), (4, note(48, 1, 127, 64, 6))]);
    let mut base = pak(&[
        ("Song\\test\\SND\\test_ORG_NM_4KEY.pt", &old),
        ("Song\\test\\SND\\Test_ORG_HD_8KEY.pt", &old),
        ("Song\\test\\SND\\kick.ogg", KICK),
    ]);
    let patch = pak(&[("song\\test\\snd\\test_org_nm_4key.pt", &new)]);

    let shown = |info: ChartInfo| (info.title, info.name, info.lane_count, info.note_count, info.bpm);
    let expected = [("test", "4KEY NM", 4, 2), ("Test", "8KEY HD", 8, 1)]
        .map(|(title, name, lane_count, note_count)| (title.to_owned(), name.to_owned(), lane_count, Some(note_count), 120.0));
    let loaded = load_files(&[("Song_test.pak", &base), ("Song_test_0001.pak", &patch)]).unwrap();
    assert_eq!(loaded.iter().map(|chart| shown(chart.info())).collect::<Vec<_>>(), expected);

    // The sound is the last entry, in front of the directory.
    let sound_end = base.len() - 24;
    base[sound_end - 10] ^= 1;
    let open_file = |name: &str| match name {
        "Song_test_0001.pak" => Ok(Cursor::new(patch.as_slice())),
        _ => Err(ErrorKind::NotFound.into()),
    };
    assert!(matches!(
        load("Song_test.pak", &base, &|_| Err(ErrorKind::NotFound.into())),
        Err(Error::Checksum(_))
    ));
    let scanned = scan("Song_test.pak", Cursor::new(base.as_slice()), &open_file).unwrap();
    assert_eq!(scanned.into_iter().map(shown).collect::<Vec<_>>(), expected);
}

#[test]
fn reports_unreadable_paks() {
    let load_pak = |pak: &[u8]| load_files(&[("Song_test.pak", pak)]);
    let pattern = pattern(&[(3, note(0, 1, 127, 64, 6))]);
    let silent = pak(&[("Song\\test\\SND\\test_ORG_NM_4KEY.pt", &pattern)]);
    assert!(matches!(load_pak(&silent), Err(Error::MissingSound(path)) if path == "song\\test\\snd\\kick.ogg"));
    assert!(matches!(load_pak(b"PK\x03\x04 not a song pak"), Err(Error::NotPak)));
    for length in 0..silent.len() {
        assert!(load_pak(&silent[..length]).is_err());
    }

    let mut damaged = silent.clone();
    damaged[FIRST_ENTRY + ENTRY_HEADER_SIZE - 1] ^= 1;
    assert!(matches!(load_pak(&damaged), Err(Error::UnreadableEntry(offset)) if offset == FIRST_ENTRY as u64));
    let mut damaged = silent;
    damaged[FIRST_ENTRY + ENTRY_HEADER_SIZE + 100] ^= 1;
    assert!(matches!(load_pak(&damaged), Err(Error::Checksum(_))));
}
