//! Picks the chart parser for a file by its extension.

use std::{io, path::Path};

use ryg_chart::Chart;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no chart parser for file extension \"{0}\"")]
    UnsupportedExtension(String),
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

/// Whether `load` has a parser for files named like `file_name`.
pub fn is_chart_file(file_name: &str) -> bool {
    Format::from_file_name(file_name).is_ok()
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
