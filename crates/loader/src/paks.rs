//! How the paks of a DJMax Trilogy song are named.

use std::iter;

use ryg_vfs::FilePath;

/// The song `<song>` that a pak named `<song>_0001.pak`, `<song>_0002.pak` and so on is a patch of. `None` for a base pak.
pub fn patched_song(file_name: &str) -> Option<&str> {
    let (stem, _) = file_name.rsplit_once('.')?;
    let (song, number) = stem.rsplit_once('_')?;

    (number.len() == 4 && number.bytes().all(|byte| byte.is_ascii_digit())).then_some(song)
}

/// The paths that the paks of the song of `pak` have: the base pak `<song>.pak` and its patches, in the order in which they replace each other's
/// files. The song has those up to the first path without a file.
pub fn pak_paths(pak: &FilePath) -> impl Iterator<Item = FilePath> {
    let name = pak.file_name();
    let song = patched_song(name).unwrap_or_else(|| name.rsplit_once('.').map_or(name, |(stem, _)| stem));
    let names = iter::once(format!("{song}.pak")).chain((1..=9999).map(move |patch| format!("{song}_{patch:04}.pak")));

    names.map(|name| pak.sibling(&name))
}
