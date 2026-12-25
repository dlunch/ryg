//! Loads songs, which takes the files that a client reads from the disk.

use std::{
    collections::BTreeMap,
    io::{Read, Seek},
    sync::Arc,
};

use ryg_animation::Animation;
use ryg_chart::{Chart, ChartInfo};
use ryg_o2jam::Difficulty;
use ryg_vfs::{FilePath, Vfs};

use crate::{Error, Format, paks};

/// What a song has to be shown while it is loaded.
pub enum Cover {
    /// The contents of an image file (bmp, jpg or png).
    Picture(Arc<[u8]>),
    /// Names the song itself.
    Scene(Animation),
}

/// The files to open a song with, whose chart file is called `name` and is `file`. `find` looks up a file on the disk by its path relative to the
/// directory of the chart file, which all paths here are relative to.
pub fn song_files<T>(name: &str, file: T, find: impl Fn(&FilePath) -> Option<T>) -> Result<Vec<(FilePath, T)>, Error> {
    let path = FilePath::from(name);
    if !matches!(Format::of(&path)?, Format::Pak) {
        return Ok(vec![(path, file)]);
    }

    let mut opened = Some(file);
    let mut files = Vec::new();
    for pak in paks::pak_paths(&path) {
        let file = if pak == path { opened.take() } else { find(&pak) };
        match file {
            Some(file) => files.push((pak, file)),
            None if files.is_empty() => return Err(ryg_vfs::Error::Missing(pak).into()),
            None => break,
        }
    }

    Ok(files)
}

/// A song whose files are read as far as they have been needed.
pub struct Song {
    files: Vfs,
    charts: Vec<ChartId>,
}

#[derive(Clone)]
enum ChartId {
    Bms(FilePath),
    Dmtr(FilePath),
    O2jam(FilePath, Difficulty),
    Vos(FilePath),
}

impl Song {
    /// Opens a song with the contents of its `song_files`, in the same order.
    pub fn open(song_files: Vec<(FilePath, Arc<[u8]>)>) -> Result<Self, Error> {
        let mut files = Vfs::default();
        for (path, contents) in song_files {
            match Format::of(&path)? {
                Format::Pak => ryg_pak::mount(&mut files, &contents)?,
                Format::Bms | Format::O2jam | Format::Vos => files.insert(path, contents),
            }
        }

        Ok(Self::new(files))
    }

    /// Opens a song with its `song_files` for nothing but `infos`, and reads no more of them than that needs.
    pub fn open_to_scan(song_files: Vec<(FilePath, impl Read + Seek)>) -> Result<Self, Error> {
        let mut files = Vfs::default();
        for (path, mut file) in song_files {
            let mut contents = Vec::new();
            match Format::of(&path)? {
                Format::Pak => {
                    ryg_pak::mount_partly(&mut files, &mut file, ryg_dmtr::is_pattern_file)?;
                    continue;
                }
                Format::O2jam => file.take(ryg_o2jam::HEADER_SIZE as u64).read_to_end(&mut contents)?,
                Format::Bms | Format::Vos => file.read_to_end(&mut contents)?,
            };
            files.insert(path, Arc::<[u8]>::from(contents));
        }

        Ok(Self::new(files))
    }

    fn new(files: Vfs) -> Self {
        let mut charts: Vec<_> = ryg_dmtr::pattern_files(&files).into_iter().map(ChartId::Dmtr).collect();
        for path in files.paths() {
            match Format::of(path) {
                Ok(Format::Bms) => charts.push(ChartId::Bms(path.clone())),
                Ok(Format::O2jam) => charts.extend(Difficulty::ALL.map(|difficulty| ChartId::O2jam(path.clone(), difficulty))),
                Ok(Format::Vos) => charts.push(ChartId::Vos(path.clone())),
                Ok(Format::Pak) | Err(_) => {}
            }
        }

        Self { files, charts }
    }

    /// Describes the charts of the song. The other methods take the index of a chart in this list.
    pub fn infos(&self) -> Result<Vec<ChartInfo>, Error> {
        let files = &self.files;
        let infos = self.charts.iter().map(|chart| {
            Ok(match chart {
                ChartId::Bms(path) => ryg_bms::scan(files, path)?,
                ChartId::Dmtr(path) => ryg_dmtr::scan(files, path)?,
                ChartId::O2jam(path, difficulty) => ryg_o2jam::scan(files, path, *difficulty)?,
                ChartId::Vos(path) => ryg_vos::load(files, path)?.info(),
            })
        });

        infos.collect()
    }

    /// The files that `cover` needs in addition. `find` is that of `song_files`.
    pub fn cover_files<T>(&self, index: usize, find: impl Fn(&FilePath) -> Option<T>) -> Result<Vec<(FilePath, T)>, Error> {
        let needed = match self.chart(index)? {
            ChartId::Bms(path) => ryg_bms::stage_file(&self.files, path)?.into_iter().collect(),
            ChartId::Dmtr(_) | ChartId::O2jam(..) | ChartId::Vos(_) => Vec::new(),
        };

        Ok(self.find_files(needed, find))
    }

    /// The files that `load` needs in addition. `find` is that of `song_files`.
    pub fn chart_files<T>(&self, index: usize, find: impl Fn(&FilePath) -> Option<T>) -> Result<Vec<(FilePath, T)>, Error> {
        let needed = match self.chart(index)? {
            ChartId::Bms(path) => ryg_bms::media_files(&self.files, path)?,
            ChartId::O2jam(path, _) => vec![vec![ryg_o2jam::sound_file(&self.files, path)?]],
            ChartId::Dmtr(_) | ChartId::Vos(_) => Vec::new(),
        };

        Ok(self.find_files(needed, find))
    }

    /// Adds the contents of files that were asked for.
    pub fn add(&mut self, files: Vec<(FilePath, Arc<[u8]>)>) {
        for (path, contents) in files {
            self.files.insert(path, contents);
        }
    }

    /// What to show while a chart is loaded, if there is something.
    pub fn cover(&self, index: usize) -> Result<Option<Cover>, Error> {
        let files = &self.files;

        Ok(match self.chart(index)? {
            ChartId::Bms(path) => match ryg_bms::stage_file(files, path)? {
                Some(paths) => Some(Cover::Picture(files.read(files.existing(&paths))?)),
                None => None,
            },
            ChartId::Dmtr(path) => ryg_dmtr::loading_scene(files, path)?.map(Cover::Scene),
            ChartId::O2jam(path, _) => ryg_o2jam::cover(files, path)?.map(Cover::Picture),
            ChartId::Vos(_) => None,
        })
    }

    pub fn load(&self, index: usize) -> Result<Chart, Error> {
        let files = &self.files;

        Ok(match self.chart(index)? {
            ChartId::Bms(path) => ryg_bms::load(files, path)?,
            ChartId::Dmtr(path) => ryg_dmtr::load(files, path)?,
            ChartId::O2jam(path, difficulty) => ryg_o2jam::load(files, path, *difficulty)?,
            ChartId::Vos(path) => ryg_vos::load(files, path)?,
        })
    }

    /// Finds each of the files that are `needed`, which is the first of its paths to exist. Those that do not exist or are there already are left out.
    fn find_files<T>(&self, needed: Vec<Vec<FilePath>>, find: impl Fn(&FilePath) -> Option<T>) -> Vec<(FilePath, T)> {
        let found = needed
            .into_iter()
            .filter_map(|paths| paths.into_iter().find_map(|path| find(&path).map(|file| (path, file))));
        // Several may be the same file.
        let found: BTreeMap<_, _> = found.filter(|(path, _)| !self.files.contains(path)).collect();

        found.into_iter().collect()
    }

    fn chart(&self, index: usize) -> Result<&ChartId, Error> {
        self.charts.get(index).ok_or(Error::MissingChart)
    }
}
