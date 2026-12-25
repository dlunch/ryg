use std::sync::Arc;

use ryg_vfs::{Error, FilePath, Vfs};

#[test]
fn finds_files_by_the_names_that_others_give_them() {
    let chart = FilePath::from("Songs\\First\\chart.bms");
    let mut files = Vfs::default();
    for path in ["songs/first/Sounds/KICK.ogg", "secret.ogg"] {
        files.insert(path.into(), Arc::<[u8]>::from(path.as_bytes()));
    }
    let find = |name: &str| files.read(&chart.sibling(name)).ok();

    let kick: Option<Arc<[u8]>> = Some(b"songs/first/Sounds/KICK.ogg"[..].into());
    assert_eq!(find("sounds\\kick.ogg"), kick);
    assert_eq!(find(".\\sounds//Kick.OGG"), kick);
    assert_eq!(files.read(&chart.sibling("Sounds/kick.wav").with_extension("ogg")).ok(), kick);
    for name in ["kick.ogg", "../../secret.ogg", "/secret.ogg", "", ".."] {
        assert_eq!(find(name), None, "{name}");
    }
    assert!(matches!(files.read(&"other.ogg".into()), Err(Error::Missing(path)) if path.as_str() == "other.ogg"));
}

#[test]
fn takes_paths_apart() {
    let path = FilePath::from("a.b/Song.PAK");
    assert_eq!(
        (path.directory().as_str(), path.file_name(), path.extension().as_str()),
        ("a.b", "Song.PAK", "pak")
    );

    let bare = FilePath::from("a.b/song");
    assert_eq!((bare.extension().as_str(), bare.with_extension("ogg").as_str()), ("", "a.b/song.ogg"));
    assert_eq!(FilePath::from("song.x").sibling("other").as_str(), "other");
}

#[test]
fn later_file_takes_the_place_of_an_earlier_one() {
    let mut files = Vfs::default();
    files.insert("song/a.pt".into(), Arc::<[u8]>::from(&b"old"[..]));
    files.insert("Song/A.pt".into(), Arc::<[u8]>::from(&b"new"[..]));

    assert_eq!(files.paths().map(FilePath::as_str).collect::<Vec<_>>(), ["Song/A.pt"]);
    assert_eq!(*files.read(&"SONG/a.pt".into()).unwrap(), *b"new");
}
