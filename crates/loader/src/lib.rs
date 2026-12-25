//! Finds chart files and picks the parser for each by its extension.

use std::{
    collections::HashMap,
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    sync::Arc,
};

use ryg_animation::Animation;
use ryg_chart::{Chart, ChartInfo};
use walkdir::WalkDir;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no chart parser for file extension \"{0}\"")]
    UnsupportedExtension(String),
    #[error("cannot read the chart file")]
    Read(#[from] io::Error),
    #[error("{0} is missing")]
    MissingFile(String),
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
        let path = match Format::from_file_name(&file.to_string_lossy()) {
            // Each chart of a song has a file of its own.
            Ok(Format::Bms) if !title.is_empty() => file.parent().unwrap_or(file),
            _ => file,
        };

        Self { title, path: path.into() }
    }
}

/// The directories and the file that `path`, as written in a chart, leads through, in lowercase. Charts are authored on
/// case-insensitive file systems, so a component stands for the entry whose name is the same in lowercase.
pub fn path_components(path: &str) -> impl Iterator<Item = String> {
    path.split(['/', '\\'])
        .filter(|component| !component.is_empty() && *component != ".")
        .map(str::to_lowercase)
}

/// The image file (bmp, jpg or png) to show while a song is loaded.
pub enum Picture<T> {
    /// Its contents, which are inside the chart file.
    Contents(Vec<u8>),
    File(T),
}

/// The picture of the song in the chart file `file_name` with contents `data`, if it has one. `find` is that of `files_to_load`.
pub fn picture<T>(file_name: &str, data: &[u8], find: impl Fn(&str) -> Option<T>) -> Result<Option<Picture<T>>, Error> {
    Ok(match Format::from_file_name(file_name)? {
        Format::Bms => ryg_bms::stage_file(data, find)?.map(Picture::File),
        Format::O2jam => ryg_o2jam::cover(data)?.map(|cover| Picture::Contents(cover.into())),
        Format::Dmtr | Format::Vos => None,
    })
}

/// The files that `load` needs besides the chart file `file_name` with contents `data`, by the name to pass them on with. `find` looks up a file by its
/// path relative to the chart file, as described at `path_components`.
pub fn files_to_load<T>(file_name: &str, data: &[u8], find: impl Fn(&str) -> Option<T>) -> Result<HashMap<String, T>, Error> {
    Ok(match Format::from_file_name(file_name)? {
        Format::Bms => ryg_bms::sound_files(data, find),
        Format::Dmtr => ryg_dmtr::other_paks(file_name, find),
        Format::O2jam => {
            let name = ryg_o2jam::sound_file(data)?;
            let file = find(&name).ok_or_else(|| Error::MissingFile(name.clone()))?;
            HashMap::from([(name, file)])
        }
        Format::Vos => HashMap::new(),
    })
}

/// Parses every chart in the file `file_name` with contents `data`. `files` has the contents of its `files_to_load`.
pub fn load(file_name: &str, data: &[u8], files: &HashMap<String, Arc<[u8]>>) -> Result<Vec<Chart>, Error> {
    Ok(match Format::from_file_name(file_name)? {
        Format::Bms => ryg_bms::load(data, files)?,
        Format::Dmtr => ryg_dmtr::load(file_name, data, files)?,
        Format::O2jam => {
            let name = ryg_o2jam::sound_file(data)?;
            ryg_o2jam::load(data, files.get(&name).ok_or(Error::MissingFile(name))?)?
        }
        Format::Vos => ryg_vos::load(data)?,
    })
}

/// What to show while `load` works, for the sake of the chart with an index in what it returns. The other parameters are those of `load`.
pub fn loading_scene(file_name: &str, data: &[u8], files: &HashMap<String, Arc<[u8]>>, index: usize) -> Result<Option<Animation>, Error> {
    Ok(match Format::from_file_name(file_name)? {
        Format::Dmtr => ryg_dmtr::loading_scene(file_name, data, files, index)?,
        Format::Bms | Format::O2jam | Format::Vos => None,
    })
}

/// Like `files_to_load`, but the files that `scan` needs.
pub fn files_to_scan<T>(file_name: &str, find: impl Fn(&str) -> Option<T>) -> Result<HashMap<String, T>, Error> {
    Ok(match Format::from_file_name(file_name)? {
        Format::Dmtr => ryg_dmtr::other_paks(file_name, find),
        Format::Bms | Format::O2jam | Format::Vos => HashMap::new(),
    })
}

/// Describes the charts that `load` returns for the file `file_name`, in the same order, without reading sounds or more of `file` than needed.
/// `files` are its `files_to_scan`.
pub fn scan<F: Read + Seek>(file_name: &str, mut file: F, files: HashMap<String, F>) -> Result<Vec<ChartInfo>, Error> {
    let mut data = Vec::new();

    Ok(match Format::from_file_name(file_name)? {
        Format::Bms => {
            file.read_to_end(&mut data)?;
            // A chart is the same without its sounds, apart from being silent.
            ryg_bms::load(&data, &HashMap::new())?.iter().map(Chart::info).collect()
        }
        Format::Dmtr => ryg_dmtr::scan(file_name, file, files)?,
        Format::O2jam => ryg_o2jam::scan(file)?,
        Format::Vos => {
            file.read_to_end(&mut data)?;
            ryg_vos::load(&data)?.iter().map(Chart::info).collect()
        }
    })
}
