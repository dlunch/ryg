use std::{io::Cursor, sync::Arc};

use ryg_loader::{Cover, Error, Song, song_files};
use ryg_vfs::FilePath;

#[path = "../../pak/tests/writer/mod.rs"]
mod writer;

use writer::pak;

type Contents = Vec<(FilePath, Arc<[u8]>)>;

/// The files of `directory` that opening `opened` takes.
fn read(opened: &str, directory: &[(&str, &[u8])]) -> Result<Contents, Error> {
    let find = find(directory);

    song_files(opened, find(&opened.into()).unwrap(), find)
}

fn find<'a>(directory: &'a [(&str, &[u8])]) -> impl Fn(&FilePath) -> Option<Arc<[u8]>> + Copy + 'a {
    |path| {
        let (_, contents) = directory.iter().find(|(name, _)| FilePath::from(*name) == *path)?;
        Some((*contents).into())
    }
}

/// A pattern with a number of notes that play the instrument `hit.ogg`.
fn pattern(note_count: u8) -> Vec<u8> {
    let mut file = [
        &b"PTFF\x00\x06\xc0\x00"[..],
        &120f32.to_le_bytes(),
        &[1, 0],
        &576u32.to_le_bytes(),
        &[0; 4],
        &[1, 0, 1, 0],
    ]
    .concat();
    file.extend(b"hit.ogg");
    file.extend([0; 57]);
    for track in 0..4 {
        let count = if track == 3 { note_count } else { 0 };
        file.extend(b"EZTR");
        file.extend([0; 70]);
        file.extend((u32::from(count) * 11).to_le_bytes());
        for index in 0..count {
            file.extend([index * 48, 0, 0, 0, 1, 1, 127, 64, 0, 6, 0]);
        }
    }
    file[12] = 4;
    file
}

#[test]
fn merges_the_paks_of_a_song_from_any_of_them() {
    let (one, two) = (pattern(1), pattern(2));
    let base = pak(&[
        ("Song\\test\\SND\\test_ORG_NM_4KEY.pt", &one),
        ("Song\\test\\SND\\test_ORG_HD_4KEY.pt", &one),
        ("Song\\test\\SND\\hit.ogg", b"replaced by the second patch"),
    ]);
    let first = pak(&[
        ("song\\TEST\\snd\\Test_org_nm_4key.pt", &two),
        ("Song\\test\\SND\\hit.ogg", b"replaced as well by it"),
    ]);
    let second = pak(&[("Song\\test\\SND\\hit.ogg", b"sound of the second patch")]);
    let directory: [(&str, &[u8]); 4] = [
        ("SONG_test.PAK", &base),
        ("Song_test_0001.pak", &first),
        ("Song_test_0002.pak", &second),
        ("Song_test_0004.pak", b"not reached, as the third patch is missing"),
    ];

    for (opened, _) in &directory[..3] {
        let song = Song::open(read(opened, &directory).unwrap()).unwrap();

        let infos = song.infos().unwrap();
        let infos: Vec<_> = infos
            .iter()
            .map(|info| (info.title.as_str(), info.name.as_str(), info.note_count))
            .collect();
        assert_eq!(infos, [("Test", "4KEY NM", Some(2)), ("test", "4KEY HD", Some(1))]);
        let chart = song.load(0).unwrap();
        assert_eq!(chart.notes.len(), 2);
        assert_eq!(
            chart.samples.values().map(|sample| &**sample).collect::<Vec<_>>(),
            [b"sound of the second patch"]
        );
        assert!(matches!(song.load(2), Err(Error::MissingChart)));
    }

    let without_base = read("Song_test_0001.pak", &directory[1..]);
    assert!(matches!(without_base, Err(Error::File(ryg_vfs::Error::Missing(path))) if path.as_str() == "Song_test.pak"));
}

#[test]
fn scans_paks_without_their_sounds() {
    let base = pak(&[
        ("Song\\test\\SND\\test_ORG_NM_4KEY.pt", &pattern(1)),
        ("Song\\test\\SND\\hit.ogg", b"what the notes sound like"),
    ]);
    let patch = pak(&[("Song\\test\\SND\\test_ORG_NM_4KEY.pt", &pattern(2))]);
    let files = vec![
        ("Song_test.pak".into(), Cursor::new(base)),
        ("Song_test_0001.pak".into(), Cursor::new(patch)),
    ];
    let song = Song::open_to_scan(files).unwrap();

    assert_eq!(song.infos().unwrap()[0].note_count, Some(2));
    assert!(matches!(song.load(0), Err(Error::Dmtr(_))));
}

#[test]
fn asks_for_the_files_that_a_chart_names() {
    let chart = b"#STAGEFILE Title.bmp\n#WAV01 hit.wav\n#WAV02 drums\\kick.wav\n#WAV03 HIT.wav\n#WAV04 missing.wav\n#00011:01020304\n#BMP01 title.bmp\n#BMP02 back.bmp\n#00004:0102";
    let directory: [(&str, &[u8]); 6] = [
        ("Song.bms", chart),
        ("Back.jpg", b"other picture"),
        ("title.png", b"picture"),
        ("hit.wav", b"hit"),
        ("hit.ogg", b"not used, as the file with the right name exists"),
        ("Drums/Kick.ogg", b"kick"),
    ];
    let mut song = Song::open(read("Song.bms", &directory).unwrap()).unwrap();
    let paths = |files: &Contents| files.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>();

    assert!(matches!(song.cover(0), Err(Error::File(ryg_vfs::Error::Missing(path))) if path.as_str() == "Title.bmp"));
    let picture = song.cover_files(0, find(&directory)).unwrap();
    assert_eq!(paths(&picture), ["title.png".into()]);
    song.add(picture);
    let Some(Cover::Picture(picture)) = song.cover(0).unwrap() else {
        panic!("no picture")
    };
    assert_eq!(*picture, *b"picture");

    // Without the picture, which has been read.
    let media = song.chart_files(0, find(&directory)).unwrap();
    assert_eq!(paths(&media), ["back.jpg".into(), "drums/kick.ogg".into(), "hit.wav".into()]);
    song.add(media);
    let chart = song.load(0).unwrap();
    let mut samples: Vec<_> = chart.samples.values().map(|sample| &**sample).collect();
    samples.sort();
    assert_eq!(samples, [&b"hit"[..], b"hit", b"kick"]);
}
