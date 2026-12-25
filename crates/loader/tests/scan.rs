use std::{
    collections::HashMap,
    fs::{self, File},
};

use ryg_loader::{files_to_scan, find_chart_files, scan};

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
    let infos = scan("Song.BMS", bms, HashMap::new()).unwrap();
    let files = files_to_scan("Song.BMS", |name| -> Option<()> { panic!("{name} is not needed") }).unwrap();
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(found, ["a.vos", "b/deeper/Song.BMS", "b/song.pak", "z.ojn"].map(|name| root.join(name)));
    assert!(files.is_empty());
    assert_eq!((infos[0].title.as_str(), infos[0].note_count, infos[0].bpm), ("Song", Some(1), 150.0));
}
