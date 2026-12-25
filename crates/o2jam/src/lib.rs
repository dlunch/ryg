//! O2Jam charts: `.ojn` note files and the `.ojm` sound containers they name.

mod ojm;
mod ojn;
mod text;

use std::io::{self, Read};

use ryg_chart::{Chart, ChartInfo};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read the OJN file")]
    Read(#[from] io::Error),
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

/// The name of the `.ojm` file that belongs to the `.ojn` file `ojn` and is next to it.
pub fn sound_file(ojn: &[u8]) -> Result<String, Error> {
    Ok(ojn::Song::parse(ojn)?.sound_file())
}

/// The picture of the song in the `.ojn` file `ojn`, as the contents of an image file.
pub fn cover(ojn: &[u8]) -> Result<Option<&[u8]>, Error> {
    Ok(Some(ojn::Song::parse(ojn)?.cover()?).filter(|cover| !cover.is_empty()))
}

/// Loads the three difficulties of an `.ojn` file, from easy to hard. `ojm` is the content of its `sound_file`.
pub fn load(ojn: &[u8], ojm: &[u8]) -> Result<Vec<Chart>, Error> {
    ojn::Song::parse(ojn)?.charts(&ojm::load(ojm)?)
}

/// Describes the charts that `load` returns for the `.ojn` file `ojn`, of which only the header is read.
pub fn scan(ojn: impl Read) -> Result<Vec<ChartInfo>, Error> {
    let mut header = Vec::new();
    ojn.take(ojn::HEADER_SIZE as u64).read_to_end(&mut header)?;

    ojn::Song::parse(&header)?.infos()
}
