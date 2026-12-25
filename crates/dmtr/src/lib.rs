//! DJMax Trilogy songs: `.pak` archives holding the patterns of a song and the sounds they play.

mod chart;
mod keys;
mod pak;
mod pattern;

use std::{
    borrow::Cow,
    io::{self, Cursor, ErrorKind, Read, Seek},
};

use ryg_chart::{Chart, ChartInfo};

use crate::pak::Pak;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read {name}")]
    Read { name: String, source: io::Error },
    #[error("cannot read the pak")]
    ReadPak(#[source] io::Error),
    #[error("not a DJMax Trilogy pak")]
    NotPak,
    #[error("unexpected end of the pak")]
    TruncatedPak,
    #[error("cannot read the pak entry at {0:#x}")]
    UnreadableEntry(u64),
    #[error("cannot unpack {name}")]
    Unpack { name: String, source: lzokay_native::Error },
    #[error("checksum mismatch in {0}")]
    Checksum(String),
    #[error("a pattern plays {0}, which is not in the pak")]
    MissingSound(String),
    #[error("not a pattern file")]
    NotPattern,
    #[error("unexpected end of the pattern")]
    TruncatedPattern,
    #[error("unknown pattern version {0:#x}")]
    UnknownVersion(u16),
    #[error("unknown pattern event {0}")]
    UnknownEvent(u8),
    #[error("a pattern of {ticks} ticks cannot be divided into measures of {ticks_per_measure}")]
    InvalidLength { ticks: u32, ticks_per_measure: u16 },
    #[error("invalid tempo {0}")]
    InvalidTempo(f32),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            ErrorKind::UnexpectedEof => Self::TruncatedPak,
            _ => Self::ReadPak(error),
        }
    }
}

/// Loads the patterns of a song, by key mode and then from easy to hard. `pak` is the content of `file_name`, either the base pak of the song or
/// one of its patches. `read_file` returns a file next to it by name, without regard to case: the other paks of the song.
pub fn load(file_name: &str, pak: &[u8], read_file: &dyn Fn(&str) -> io::Result<Vec<u8>>) -> Result<Vec<Chart>, Error> {
    let open_file = |name: &str| Ok(Cursor::new(Cow::Owned(read_file(name)?)));
    let pak = read_paks(file_name, Cursor::new(Cow::Borrowed(pak)), &open_file, |_| true)?;

    chart::load(&pak)
}

/// Describes the charts that `load` returns. Of the paks, only the patterns and the headers of the other entries are read.
pub fn scan<F: Read + Seek>(file_name: &str, pak: F, open_file: &dyn Fn(&str) -> io::Result<F>) -> Result<Vec<ChartInfo>, Error> {
    let pak = read_paks(file_name, pak, open_file, |path| path.ends_with(b".pt"))?;

    chart::scan(&pak)
}

/// The song `<song>` that a pak named `<song>_0001.pak`, `<song>_0002.pak` and so on is a patch of. `None` for a base pak.
pub fn patched_song(file_name: &str) -> Option<&str> {
    let (stem, _) = file_name.rsplit_once('.')?;
    let (song, number) = stem.rsplit_once('_')?;

    (number.len() == 4 && number.bytes().all(|byte| byte.is_ascii_digit())).then_some(song)
}

/// Gathers the base pak `<song>.pak` and its patches in the order in which they replace each other's files. The content of an entry is read if
/// `is_needed` says so of its lower-case path.
fn read_paks<F: Read + Seek>(
    file_name: &str,
    mut opened: F,
    open_file: &dyn Fn(&str) -> io::Result<F>,
    is_needed: impl Fn(&[u8]) -> bool,
) -> Result<Pak, Error> {
    let song = patched_song(file_name).unwrap_or_else(|| file_name.rsplit_once('.').map_or(file_name, |(stem, _)| stem));

    let mut pak = Pak::default();
    for patch in 0..=9999 {
        let name = match patch {
            0 => format!("{song}.pak"),
            _ => format!("{song}_{patch:04}.pak"),
        };
        if name.eq_ignore_ascii_case(file_name) {
            pak.add(&mut opened, &is_needed)?;
            continue;
        }
        match open_file(&name) {
            Ok(mut file) => pak.add(&mut file, &is_needed)?,
            Err(error) if patch > 0 && error.kind() == ErrorKind::NotFound => break,
            Err(source) => return Err(Error::Read { name, source }),
        }
    }

    Ok(pak)
}
