//! Finds chart files and picks the parser for each by its extension.

use std::{
    io::{self, Read, Seek},
    path::{Path, PathBuf},
};

use ryg_chart::{Chart, ChartInfo};
use walkdir::WalkDir;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no chart parser for file extension \"{0}\"")]
    UnsupportedExtension(String),
    #[error("cannot read the chart file")]
    Read(#[from] io::Error),
    #[error(transparent)]
    Bms(#[from] ryg_bms::Error),
    #[error(transparent)]
    Dmtr(#[from] ryg_dmtr::Error),
    #[error(transparent)]
    O2jam(#[from] ryg_o2jam::Error),
    #[error(transparent)]
    Vos(#[from] ryg_vos::Error),
}

enum Format {
    Bms,
    Dmtr,
    O2jam,
    Vos,
}

impl Format {
    fn from_file_name(file_name: &str) -> Result<Self, Error> {
        let extension = Path::new(file_name).extension().unwrap_or_default().to_string_lossy().to_lowercase();

        Ok(match extension.as_str() {
            "bms" | "bme" | "bml" | "pms" => Self::Bms,
            "ojn" => Self::O2jam,
            "pak" => Self::Dmtr,
            "vos" => Self::Vos,
            _ => return Err(Error::UnsupportedExtension(extension)),
        })
    }
}

/// Whether files named like `file_name` are to be listed: `load` has a parser for them, and they are not a patch that is loaded with its base file.
pub fn is_chart_file(file_name: &str) -> bool {
    match Format::from_file_name(file_name) {
        Ok(Format::Dmtr) => ryg_dmtr::patched_song(file_name).is_none(),
        Ok(_) => true,
        Err(_) => false,
    }
}

/// The chart files in `directory` and the directories below it, in the order of their names. A directory that cannot be read is an error among them.
pub fn find_chart_files(directory: &Path) -> impl Iterator<Item = io::Result<PathBuf>> {
    let entries = WalkDir::new(directory).follow_links(true).sort_by_file_name().into_iter();

    entries.filter_map(|entry| match entry {
        Ok(entry) => (entry.file_type().is_file() && is_chart_file(&entry.file_name().to_string_lossy())).then(|| Ok(entry.into_path())),
        Err(error) => Some(Err(error.into())),
    })
}

/// The directories and the file that `path`, as written in a chart, leads through, in lowercase. Charts are authored on
/// case-insensitive file systems, so a component stands for the entry whose name is the same in lowercase.
pub fn path_components(path: &str) -> impl Iterator<Item = String> {
    path.split(['/', '\\'])
        .filter(|component| !component.is_empty() && *component != ".")
        .map(str::to_lowercase)
}

/// Parses every chart in the file `file_name` with contents `data`. `read_file` returns a file the chart refers to, by its
/// path relative to the chart file.
pub fn load(file_name: &str, data: &[u8], read_file: &dyn Fn(&str) -> io::Result<Vec<u8>>) -> Result<Vec<Chart>, Error> {
    Ok(match Format::from_file_name(file_name)? {
        Format::Bms => ryg_bms::load(data, read_file)?,
        Format::Dmtr => ryg_dmtr::load(file_name, data, read_file)?,
        Format::O2jam => ryg_o2jam::load(data, read_file)?,
        Format::Vos => ryg_vos::load(data)?,
    })
}

/// Describes the charts that `load` returns for the file `file_name`, in the same order, without reading sounds or more of `file` than needed.
/// `open_file` opens a file the chart refers to, by its path relative to the chart file.
pub fn scan<F: Read + Seek>(file_name: &str, mut file: F, open_file: &dyn Fn(&str) -> io::Result<F>) -> Result<Vec<ChartInfo>, Error> {
    let mut data = Vec::new();

    Ok(match Format::from_file_name(file_name)? {
        Format::Bms => {
            file.read_to_end(&mut data)?;
            // A chart is the same without its sounds, apart from being silent.
            let charts = ryg_bms::load(&data, &|_| Err(io::ErrorKind::NotFound.into()))?;
            charts.iter().map(Chart::info).collect()
        }
        Format::Dmtr => ryg_dmtr::scan(file_name, file, open_file)?,
        Format::O2jam => ryg_o2jam::scan(file)?,
        Format::Vos => {
            file.read_to_end(&mut data)?;
            ryg_vos::load(&data)?.iter().map(Chart::info).collect()
        }
    })
}
