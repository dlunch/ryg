//! Finds chart files and picks the parser for each by its extension.

mod paks;
mod song;

use std::{
    io,
    path::{Path, PathBuf},
};

use ryg_chart::ChartInfo;
use ryg_vfs::FilePath;
use walkdir::WalkDir;

pub use self::song::{Cover, Song, song_files};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no chart parser for file extension \"{0}\"")]
    UnsupportedExtension(String),
    #[error("cannot read the chart file")]
    Read(#[from] io::Error),
    #[error("the song has changed since it was scanned")]
    MissingChart,
    #[error(transparent)]
    File(#[from] ryg_vfs::Error),
    #[error(transparent)]
    Bms(#[from] ryg_bms::Error),
    #[error(transparent)]
    Dmtr(#[from] ryg_dmtr::Error),
    #[error(transparent)]
    O2jam(#[from] ryg_o2jam::Error),
    #[error(transparent)]
    Pak(#[from] ryg_pak::Error),
    #[error(transparent)]
    Vos(#[from] ryg_vos::Error),
}

/// Of a chart file on the disk.
enum Format {
    Bms,
    O2jam,
    /// An archive with the charts of a song.
    Pak,
    Vos,
}

impl Format {
    fn of(path: &FilePath) -> Result<Self, Error> {
        let extension = path.extension();

        Ok(match extension.as_str() {
            "bms" | "bme" | "bml" | "pms" => Self::Bms,
            "ojn" => Self::O2jam,
            "pak" => Self::Pak,
            "vos" => Self::Vos,
            _ => return Err(Error::UnsupportedExtension(extension)),
        })
    }
}

/// Whether the file at `path` is to be listed: `Song` can open it, and it is not a patch that is opened with its base file.
pub fn is_chart_file(path: &FilePath) -> bool {
    match Format::of(path) {
        Ok(Format::Pak) => paks::patched_song(path.file_name()).is_none(),
        Ok(_) => true,
        Err(_) => false,
    }
}

/// The chart files in `directory` and the directories below it, in the order of their names. A directory that cannot be read is an error among them.
pub fn find_chart_files(directory: &Path) -> impl Iterator<Item = io::Result<PathBuf>> {
    let entries = WalkDir::new(directory).follow_links(true).sort_by_file_name().into_iter();

    entries.filter_map(|entry| match entry {
        Ok(entry) => {
            (entry.file_type().is_file() && is_chart_file(&entry.file_name().to_string_lossy().as_ref().into())).then(|| Ok(entry.into_path()))
        }
        Err(error) => Some(Err(error.into())),
    })
}

/// Tells whether charts are of the same song. Sorts by title.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub struct SongKey {
    /// In lowercase.
    title: String,
    /// The file or the directory that has all charts of the song.
    path: PathBuf,
}

impl SongKey {
    /// The key of a chart in `file` that `info` describes.
    pub fn new(file: &Path, info: &ChartInfo) -> Self {
        let title = info.title.trim().to_lowercase();
        let path = match Format::of(&file.to_string_lossy().as_ref().into()) {
            // Each chart of a song has a file of its own.
            Ok(Format::Bms) if !title.is_empty() => file.parent().unwrap_or(file),
            _ => file,
        };

        Self { title, path: path.into() }
    }
}
