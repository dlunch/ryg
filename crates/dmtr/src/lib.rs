//! DJMax Trilogy songs: `.pak` archives holding the patterns of a song and the sounds they play.

mod animation;
mod chart;
mod clip;
mod keys;
mod pak;
mod pattern;
mod timeline;

use std::{
    collections::HashMap,
    io::{self, Cursor, ErrorKind, Read, Seek},
    iter,
    sync::Arc,
};

use image::ImageError;
use ryg_animation::Animation;
use ryg_chart::{Chart, ChartInfo};
use zerocopy::{FromBytes, Immutable, KnownLayout, Unaligned};

use crate::pak::Pak;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} is missing")]
    MissingPak(String),
    #[error("cannot read the pak")]
    Read(#[source] io::Error),
    #[error("not a DJMax Trilogy pak")]
    NotPak,
    #[error("unexpected end of the pak")]
    TruncatedPak,
    #[error("cannot read the pak entry at {0:#x}")]
    UnreadableEntry(u64),
    #[error("cannot unpack {path}")]
    Unpack { path: String, source: lzokay_native::Error },
    #[error("checksum mismatch in {0}")]
    Checksum(String),
    #[error("{0} is not in the pak")]
    MissingFile(String),
    #[error("unexpected end of a file in the pak")]
    Truncated,
    #[error("not a pattern file")]
    NotPattern,
    #[error("unknown pattern version {0:#x}")]
    UnknownVersion(u16),
    #[error("unknown pattern event {0}")]
    UnknownEvent(u8),
    #[error("a pattern of {ticks} ticks cannot be divided into measures of {ticks_per_measure}")]
    InvalidLength { ticks: u32, ticks_per_measure: u16 },
    #[error("invalid tempo {0}")]
    InvalidTempo(f32),
    #[error("not a timeline or clip file")]
    NotAnimation,
    #[error("unknown clip version {0:#x}")]
    UnknownClipVersion(u32),
    #[error("unknown timeline cue {0}")]
    UnknownCue(u32),
    #[error("unknown picture cycle {0}")]
    UnknownCycle(u32),
    #[error("unknown blend factor {0}")]
    UnknownBlendFactor(u32),
    #[error(transparent)]
    Image(#[from] ImageError),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            ErrorKind::UnexpectedEof => Self::TruncatedPak,
            _ => Self::Read(error),
        }
    }
}

/// The other paks of the song that the pak `file_name` belongs to, by name. `find` looks up a file next to it by name, without regard to case.
pub fn other_paks<T>(file_name: &str, find: impl Fn(&str) -> Option<T>) -> HashMap<String, T> {
    pak_names(file_name)
        .filter(|name| !name.eq_ignore_ascii_case(file_name))
        .map_while(|name| find(&name).map(|file| (name, file)))
        .collect()
}

/// Loads the patterns of a song, by key mode and then from easy to hard. `pak` is the content of `file_name`, either the base pak of the song or
/// one of its patches, and `files` has the contents of its `other_paks`.
pub fn load(file_name: &str, pak: &[u8], files: &HashMap<String, Arc<[u8]>>) -> Result<Vec<Chart>, Error> {
    let pak = open(file_name, pak, files)?;

    chart::load(&pak)
}

/// The animation that the game shows, over and over, while it loads the chart with an index in what `load` returns. The parameters are those of `load`.
pub fn loading_scene(file_name: &str, pak: &[u8], files: &HashMap<String, Arc<[u8]>>, index: usize) -> Result<Option<Animation>, Error> {
    let pak = open(file_name, pak, files)?;
    let Some(file) = chart::pattern_files(&pak).nth(index) else {
        return Ok(None);
    };

    animation::load(&pak, &file.loading_scene_path())
}

/// Describes the charts that `load` returns. Of the paks, only the patterns and the headers of the other entries are read.
pub fn scan<F: Read + Seek>(file_name: &str, pak: F, mut files: HashMap<String, F>) -> Result<Vec<ChartInfo>, Error> {
    let pak = read_paks(file_name, pak, |name| files.remove(name), |path| path.ends_with(b".pt"))?;

    chart::scan(&pak)
}

/// The song `<song>` that a pak named `<song>_0001.pak`, `<song>_0002.pak` and so on is a patch of. `None` for a base pak.
pub fn patched_song(file_name: &str) -> Option<&str> {
    let (stem, _) = file_name.rsplit_once('.')?;
    let (song, number) = stem.rsplit_once('_')?;

    (number.len() == 4 && number.bytes().all(|byte| byte.is_ascii_digit())).then_some(song)
}

/// The names that the paks of the song of `file_name` have: the base pak `<song>.pak` and its patches, in the order in which they replace each
/// other's files. The song has those up to the first name without a file.
fn pak_names(file_name: &str) -> impl Iterator<Item = String> {
    let song = patched_song(file_name).unwrap_or_else(|| file_name.rsplit_once('.').map_or(file_name, |(stem, _)| stem));

    iter::once(format!("{song}.pak")).chain((1..=9999).map(move |patch| format!("{song}_{patch:04}.pak")))
}

/// Gathers the paks of a song with all their entries. The parameters are those of `load`.
fn open(file_name: &str, pak: &[u8], files: &HashMap<String, Arc<[u8]>>) -> Result<Pak, Error> {
    let take = |name: &str| files.get(name).map(|file| Cursor::new(&file[..]));

    read_paks(file_name, Cursor::new(pak), take, |_| true)
}

/// Gathers the paks of a song: `opened`, which is `file_name`, and those that `take` returns by name. The content of an entry is read if `is_needed`
/// says so of its lower-case path.
fn read_paks<F: Read + Seek>(
    file_name: &str,
    mut opened: F,
    mut take: impl FnMut(&str) -> Option<F>,
    is_needed: impl Fn(&[u8]) -> bool,
) -> Result<Pak, Error> {
    let mut pak = Pak::default();
    for (patch, name) in pak_names(file_name).enumerate() {
        if name.eq_ignore_ascii_case(file_name) {
            pak.add(&mut opened, &is_needed)?;
            continue;
        }
        match take(&name) {
            Some(mut file) => pak.add(&mut file, &is_needed)?,
            None if patch > 0 => break,
            None => return Err(Error::MissingPak(name)),
        }
    }

    Ok(pak)
}

/// The part of a path up to its last separator.
fn directory(path: &[u8]) -> &[u8] {
    &path[..path.iter().rposition(|byte| *byte == b'\\').map_or(0, |separator| separator + 1)]
}

/// Takes a value off the front of `rest`.
fn take<'a, T: FromBytes + KnownLayout + Immutable + Unaligned>(rest: &mut &'a [u8]) -> Result<&'a T, Error> {
    let (value, next) = T::ref_from_prefix(rest).map_err(|_| Error::Truncated)?;
    *rest = next;

    Ok(value)
}

/// The name in a field of a fixed size. What comes after its end has no meaning.
fn name(field: &[u8]) -> &[u8] {
    field.split(|byte| *byte == 0).next().unwrap_or_default()
}
