//! O2Jam charts: `.ojn` note files and the `.ojm` sound containers they name.

mod ojm;
mod ojn;
mod text;

use std::sync::Arc;

use ryg_chart::{Chart, ChartInfo};
use ryg_vfs::{FilePath, Vfs};

use self::ojn::Song;
pub use self::ojn::{Difficulty, HEADER_SIZE};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    File(#[from] ryg_vfs::Error),
    #[error("not an OJN file")]
    NotOjn,
    #[error("unexpected end of the {0} file")]
    Truncated(&'static str),
    #[error("measure number {0} is out of range")]
    InvalidMeasure(u32),
    #[error("invalid measure length {0}")]
    InvalidMeasureLength(f32),
    #[error("invalid tempo {0}")]
    InvalidTempo(f32),
    #[error("unknown sound container signature {0:?}")]
    UnknownContainer([u8; 4]),
    #[error("unknown M30 encryption {0}")]
    UnknownEncryption(u32),
    #[error("unknown M30 sample kind {0:#x}")]
    UnknownSampleKind(u32),
}

/// The `.ojm` file that belongs to the `.ojn` file at `path`.
pub fn sound_file(files: &Vfs, path: &FilePath) -> Result<FilePath, Error> {
    Ok(path.sibling(&Song::parse(&files.read(path)?)?.sound_file()))
}

/// The picture of the song in the `.ojn` file at `path`, as the contents of an image file.
pub fn cover(files: &Vfs, path: &FilePath) -> Result<Option<Arc<[u8]>>, Error> {
    let file = files.read(path)?;
    let cover = Song::parse(&file)?.cover()?;

    Ok((!cover.is_empty()).then(|| cover.into()))
}

/// Loads one of the charts of the `.ojn` file at `path`, with the sounds in its `sound_file`.
pub fn load(files: &Vfs, path: &FilePath, difficulty: Difficulty) -> Result<Chart, Error> {
    let file = files.read(path)?;
    let song = Song::parse(&file)?;
    let samples = ojm::load(&files.read(&path.sibling(&song.sound_file()))?)?;

    song.chart(difficulty, samples)
}

/// Describes the chart that `load` returns. The first `HEADER_SIZE` bytes of the `.ojn` file are enough for it.
pub fn scan(files: &Vfs, path: &FilePath, difficulty: Difficulty) -> Result<ChartInfo, Error> {
    Song::parse(&files.read(path)?)?.info(difficulty)
}
