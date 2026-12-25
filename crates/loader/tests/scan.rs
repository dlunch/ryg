use std::fs::{self, File};

use ryg_loader::{Song, find_chart_files, song_files};

#[test]
fn finds_charts_and_scans_them_without_their_sounds() {
    let root = std::env::temp_dir().join(format!("ryg-scan-{}", std::process::id()));
    fs::create_dir_all(root.join("b/deeper")).unwrap();
    for name in [
        "z.ojn",
        "z.ojm",
        "b/song.pak",
        "b/song_0001.pak",
        "b/deeper/Song.BMS",
        "b/deeper/kick.wav",
        "a.vos",
    ] {
        fs::write(root.join(name), "#TITLE Song\n#BPM 150\n#WAV01 kick.wav\n#00011:01\n").unwrap();
    }

    let found: Vec<_> = find_chart_files(&root).map(Result::unwrap).collect();
    let bms = File::open(root.join("b/deeper/Song.BMS")).unwrap();
    let files = song_files("Song.BMS", bms, |name| panic!("{name} is not needed")).unwrap();
    let infos = Song::open_to_scan(files).unwrap().infos().unwrap();
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(found, ["a.vos", "b/deeper/Song.BMS", "b/song.pak", "z.ojn"].map(|name| root.join(name)));
    assert_eq!((infos[0].title.as_str(), infos[0].note_count, infos[0].bpm), ("Song", Some(1), 150.0));
}
