use std::sync::Arc;

use ryg_chart::{Beat, BgmAction, Chart, MidiMessage, Sound};
use ryg_vfs::Vfs;
use ryg_vos::Error;

const TITLE: &str = "노래";

/// Time in 1/768 beats, length, channel, key, velocity.
type TestNote = (i32, u32, u8, u8, u8);

/// Channel, key, velocity, length.
type TestSound = (u8, u8, u8, f64);

struct Playable {
    array: u8,
    index: u32,
    lane: u8,
    hold: bool,
}

/// 4/4 with a tempo change to 240 bpm at beat 4 and a 3/4 measure from beat 6 on, at 120 ticks per beat.
fn midi() -> Vec<u8> {
    let conductor = [
        &b"\x83\x60\xff\x51\x03\x03\xd0\x90"[..],
        b"\x81\x70\xff\x58\x04\x03\x02\x18\x08",
        b"\x00\xff\x2f\x00",
    ];
    let instrument = [
        // Program 5 and a note that is in the note arrays as well.
        &b"\x00\xc0\x05\x00\x90\x3c\x40\x78\x80\x3c\x00"[..],
        // Volume 128, a tempo event at beat 1, then volume 100 under the running status from before it.
        b"\x00\xb0\x07\x80\x00\xff\x51\x03\x07\xa1\x20\x78\x07\x64",
        b"\x00\xff\x2f\x00",
    ];

    let mut file = b"MThd\x00\x00\x00\x06\x00\x01\x00\x02\x00\x78".to_vec();
    for track in [conductor.concat(), instrument.concat()] {
        file.extend(b"MTrk");
        file.extend((track.len() as u32).to_be_bytes());
        file.extend(track);
    }
    file
}

fn segmented(arrays: &[(u32, &[TestNote])], playable: &[Playable]) -> Vec<u8> {
    let record = |array: usize, index: usize, (time, length, channel, key, velocity): TestNote, copy: bool| {
        let play = playable.iter().find(|play| (play.array as usize, play.index as usize) == (array, index));
        let assignment = play.map_or(0, |play| 0x80 | play.lane << 4) | array as u8;
        // The hold flag of the original is wrong when it differs from that of the copy.
        let hold = play.is_some_and(|play| play.hold && copy);
        let mut bytes = [time.to_le_bytes(), length.to_le_bytes()].concat();
        bytes.extend([0x90 | channel, key, velocity, assignment, u8::from(hold) << 7]);
        bytes
    };
    let array = |instrument: u32, records: Vec<Vec<u8>>| {
        let count = records.len() as u32;
        [&instrument.to_le_bytes()[..], &count.to_le_bytes(), &[0; 14], &records.concat()].concat()
    };

    let mut info = [&b"VOS1\x00\x01"[..], &[0; 64], b"\x04EDIT"].concat();
    for string in [&encoding_rs::EUC_KR.encode(TITLE).0[..], b"Artist", b"", b""] {
        info.push(string.len() as u8);
        info.extend(string);
    }
    info.extend([0; 6]);
    info.push(4);
    info.extend([0; 1023]);
    for (index, (instrument, notes)) in arrays.iter().enumerate() {
        info.extend(array(
            *instrument,
            (0..).zip(*notes).map(|(note, event)| record(index, note, *event, false)).collect(),
        ));
    }
    let copies = playable.iter().map(|play| {
        let (array, index) = (play.array as usize, play.index as usize);
        record(array, index, arrays[array].1[index], true)
    });
    info.extend(array(0, copies.collect()));

    let midi = midi();
    let info_offset = 4 + 3 * 20;
    let midi_offset = info_offset + info.len() as u32;
    let end = midi_offset + midi.len() as u32;
    let mut file = 3u32.to_le_bytes().to_vec();
    for (offset, name) in [(info_offset, b"inf"), (midi_offset, b"mid"), (end, b"EOF")] {
        file.extend(offset.to_le_bytes());
        file.extend(name);
        file.extend([0; 13]);
    }
    [file, info, midi].concat()
}

fn can(version: &[u8; 6], title: &[u8], arrays: &[(u32, &[TestNote])], silent: &[i32], playable: &[Playable]) -> Vec<u8> {
    let mut track = version.to_vec();
    for string in [title, b"Artist", b"", b"", b""] {
        track.extend((string.len() as u16).to_le_bytes());
        track.extend(string);
    }
    track.extend([0; 11 + 8 + 1024]);
    track.extend((arrays.len() as u32).to_le_bytes());
    track.extend(1u32.to_le_bytes());
    for (instrument, _) in arrays {
        track.push(4);
        track.extend(instrument.to_le_bytes());
    }
    track.extend([0, 6]);
    track.extend(b"\x0a\x00Mixed Mode");
    track.extend([0; 4]);
    for (array, (_, notes)) in arrays.iter().enumerate() {
        track.extend((notes.len() as u32).to_le_bytes());
        for (index, (time, length, channel, key, velocity)) in notes.iter().enumerate() {
            let play = playable.iter().find(|play| (play.array as usize, play.index as usize) == (array, index));
            track.push(0);
            track.extend(time.to_le_bytes());
            track.extend([*key, *channel, *velocity, u8::from(play.is_some()), 1]);
            track.push(u8::from(play.is_some_and(|play| play.hold)));
            track.extend(length.to_le_bytes());
            track.push(if play.is_some() { 0 } else { 0xff });
        }
    }
    if version != b"VOS006" {
        track.extend((silent.len() as u32).to_le_bytes());
        for time in silent {
            track.extend(time.to_le_bytes());
            track.extend([4, 200, 0, 1]);
        }
    }
    track.extend((playable.len() as u32).to_le_bytes());
    for play in playable {
        track.push(play.array);
        track.extend(play.index.to_le_bytes());
        track.push(play.lane);
    }

    let mut file = 2u32.to_le_bytes().to_vec();
    for (name, content) in [(&b"Vosctemp.trk"[..], track), (b"VOSCTEMP.mid", midi())] {
        file.extend((name.len() as u32).to_le_bytes());
        file.extend(name);
        file.extend((content.len() as u32).to_le_bytes());
        file.extend(content);
    }
    file
}

fn load(file: &[u8]) -> Result<Chart, Error> {
    let mut files = Vfs::default();
    files.insert("song.vos".into(), Arc::<[u8]>::from(file));
    ryg_vos::load(&files, &"song.vos".into())
}

fn midi_note(sound: Sound) -> TestSound {
    let Sound::MidiNote {
        channel,
        key,
        velocity,
        length,
    } = sound
    else {
        panic!("not a MIDI note");
    };
    (channel.as_int(), key.as_int(), velocity.as_int(), length.0)
}

fn notes(chart: &Chart) -> Vec<(u8, f64, Option<f64>, TestSound)> {
    let note = |note: &ryg_chart::Note| (note.lane, note.beat.0, note.hold_end.map(|end| end.0), midi_note(note.sound.unwrap()));
    chart.notes.iter().map(note).collect()
}

fn background(chart: &Chart) -> Vec<(f64, TestSound)> {
    let events = chart.bgm.iter().filter_map(|event| match event.action {
        BgmAction::Play(sound) => Some((event.beat.0, midi_note(sound))),
        BgmAction::Midi { .. } => None,
    });
    events.collect()
}

fn programs(chart: &Chart) -> Vec<(f64, u8, u8)> {
    let events = chart.bgm.iter().filter_map(|event| match event.action {
        BgmAction::Midi {
            channel,
            message: MidiMessage::ProgramChange { program },
        } => Some((event.beat.0, channel.as_int(), program.as_int())),
        _ => None,
    });
    events.collect()
}

const MELODY: &[TestNote] = &[(0, 384, 0, 60, 100), (768, 1536, 0, 62, 200), (3072, 96, 0, 64, 90)];
const DRUMS: &[TestNote] = &[(-768, 0, 9, 51, 100), (384, 0, 9, 36, 80), (6912, 0, 9, 38, 80)];

#[test]
fn loads_segmented_container() {
    let playable = [
        Playable {
            array: 0,
            index: 1,
            lane: 6,
            hold: true,
        },
        Playable {
            array: 1,
            index: 1,
            lane: 0,
            hold: false,
        },
    ];
    let chart = load(&segmented(&[(5, MELODY), (0x8000_0000, DRUMS)], &playable)).unwrap();

    assert_eq!(
        (&*chart.title, &*chart.artist, &*chart.name, chart.lane_count),
        (TITLE, "Artist", "Level 5", 7)
    );
    assert_eq!(notes(&chart), [(0, 0.5, None, (9, 36, 80, 0.0)), (6, 1.0, Some(3.0), (0, 62, 127, 2.0))]);
    // The drum note before the start is left out.
    assert_eq!(
        background(&chart),
        [(0.0, (0, 60, 100, 0.5)), (4.0, (0, 64, 90, 0.125)), (9.0, (9, 38, 80, 0.0))]
    );
}

#[test]
fn loads_can_container() {
    let playable = [
        Playable {
            array: 1,
            index: 1,
            lane: 3,
            hold: false,
        },
        Playable {
            array: 0,
            index: 1,
            lane: 2,
            hold: true,
        },
    ];
    for version in [b"VOS006", b"VOS008", b"VOS009", b"VOS022"] {
        // The title is cut off in the middle of a character.
        let title = &encoding_rs::EUC_KR.encode("노래방").0[..5];
        let chart = load(&can(version, title, &[(5, MELODY), (0x80, DRUMS)], &[], &playable)).unwrap();

        assert_eq!(
            (&*chart.title, &*chart.artist, &*chart.name, chart.lane_count),
            (TITLE, "Artist", "Level 7", 7)
        );
        assert_eq!(notes(&chart), [(3, 0.5, None, (9, 36, 80, 0.0)), (2, 1.0, Some(3.0), (0, 62, 127, 2.0))]);
        assert_eq!(
            background(&chart),
            [(0.0, (0, 60, 100, 0.5)), (4.0, (0, 64, 90, 0.125)), (9.0, (9, 38, 80, 0.0))]
        );
    }
}

#[test]
fn loads_notes_without_sound_and_repeated_assignments() {
    let melody = || Playable {
        array: 0,
        index: 0,
        lane: 1,
        hold: false,
    };
    let silent = Playable {
        array: 1,
        index: 1,
        lane: 3,
        hold: false,
    };
    let chart = load(&can(b"VOS022", b"", &[(5, MELODY)], &[0, 1152], &[melody(), melody(), silent])).unwrap();

    let notes = chart.notes.iter().map(|note| (note.lane, note.beat.0, note.sound.is_some()));
    assert_eq!(notes.collect::<Vec<_>>(), [(1, 0.0, true), (3, 1.5, false)]);
}

#[test]
fn reads_timing_and_channel_state_from_midi_file() {
    let chart = load(&segmented(&[(5, MELODY), (0x8000_0000, DRUMS)], &[])).unwrap();

    assert_eq!([4.0, 6.0].map(|beat| chart.timing.time_at(Beat(beat))), [2.0, 2.5]);
    assert_eq!(chart.bar_lines, [0.0, 4.0, 6.0, 9.0].map(Beat));

    let messages = chart.bgm.iter().filter_map(|event| match event.action {
        BgmAction::Midi { channel, message } => Some((event.beat.0, channel.as_int(), message)),
        BgmAction::Play(_) => None,
    });
    let volume = |value: u8| MidiMessage::Controller {
        controller: 7.into(),
        value: value.into(),
    };
    let expected = [
        (0.0, 0, MidiMessage::ProgramChange { program: 5.into() }),
        (1.0, 0, volume(127)),
        (2.0, 0, volume(100)),
    ];
    assert_eq!(messages.collect::<Vec<_>>(), expected);
}

#[test]
fn selects_instruments_the_midi_file_lacks() {
    let bass: &[TestNote] = &[(1536, 96, 1, 40, 100)];
    let chart = load(&can(b"VOS022", b"", &[(5, MELODY), (33, bass), (30, MELODY), (0x80, DRUMS)], &[], &[])).unwrap();

    // Channel 0 has program 5 in the MIDI file.
    assert_eq!(programs(&chart), [(0.0, 0, 5), (0.0, 0, 30), (2.0, 1, 33)]);
}

#[test]
fn decodes_gbk_when_the_text_is_not_korean() {
    let title = encoding_rs::GBK.encode("魔法少女達の百年祭").0;

    assert_eq!(load(&can(b"VOS022", &title, &[], &[], &[])).unwrap().title, "魔法少女達の百年祭");
}

#[test]
fn rejects_malformed_files() {
    let playable = || Playable {
        array: 0,
        index: 1,
        lane: 6,
        hold: true,
    };
    let files = [
        segmented(&[(5, MELODY)], &[playable()]),
        can(b"VOS022", b"Title", &[(5, MELODY)], &[], &[playable()]),
    ];
    for file in files {
        for length in 0..file.len() {
            assert!(load(&file[..length]).is_err(), "{length}");
        }
    }

    assert!(load(&can(b"VOS022", b"", &[(5, MELODY)], &[], &[Playable { array: 1, ..playable() }])).is_err());
    assert!(load(&can(b"VOS022", b"", &[(5, &[(0, 0, 0, 128, 100)])], &[], &[])).is_err());
    assert!(load(&segmented(&[(5, MELODY)], &[Playable { lane: 7, ..playable() }])).is_err());
}

#[test]
fn plays_unhittable_notes_as_background() {
    let playable = |index, hold| Playable {
        array: 0,
        index,
        lane: 2,
        hold,
    };
    // A hold from beat 0 to 2, a note at its start, one inside it and one at its end.
    let stacked: &[TestNote] = &[(0, 1536, 0, 60, 100), (0, 96, 0, 61, 100), (768, 96, 0, 62, 100), (1536, 96, 0, 63, 100)];
    let chart = load(&segmented(
        &[(5, stacked)],
        &[playable(0, true), playable(1, false), playable(2, false), playable(3, false)],
    ))
    .unwrap();

    assert_eq!(
        notes(&chart),
        [(2, 0.0, Some(2.0), (0, 60, 100, 2.0)), (2, 2.0, None, (0, 63, 100, 0.125))]
    );
    assert_eq!(background(&chart), [(0.0, (0, 61, 100, 0.125)), (1.0, (0, 62, 100, 0.125))]);
}
