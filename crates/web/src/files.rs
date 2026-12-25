use std::{collections::BTreeMap, sync::Arc};

use anyhow::anyhow;
use futures_util::{StreamExt, TryStreamExt, stream};
use js_sys::{Array, Error, Reflect, Uint8Array};
use ryg_chart::{Chart, ChartInfo};
use ryg_loader::{Cover, Song};
use ryg_vfs::FilePath;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, FileList};

/// How many files are read at the same time.
pub const CONCURRENT_READS: usize = 8;

/// Files the player has picked. Nothing is read from the disk until it is needed.
#[derive(Clone, Default)]
pub struct PickedFiles(BTreeMap<FilePath, File>);

impl PickedFiles {
    /// Adds files with their paths, and returns the paths of those that may contain charts and are new. A file takes the place of one with the same path.
    pub fn add(&mut self, files: impl IntoIterator<Item = (String, File)>) -> Vec<FilePath> {
        let mut chart_files = Vec::new();
        for (path, file) in files {
            let path = FilePath::from(path.as_str());
            let is_new = self.0.insert(path.clone(), file).is_none();
            if is_new && ryg_loader::is_chart_file(&path) {
                chart_files.push(path);
            }
        }

        chart_files
    }

    /// Describes the charts in the file at `path`.
    pub async fn scan(&self, path: &FilePath) -> anyhow::Result<Vec<ChartInfo>> {
        Ok(self.open(path).await?.infos()?)
    }

    /// Loads the chart with an index in the file at `path`. If its song has a picture, passes the image file to `show_picture` before the files that
    /// take long are read.
    pub async fn load(&self, path: &FilePath, index: usize, show_picture: impl AsyncFnOnce(&[u8])) -> anyhow::Result<Chart> {
        let find = |name: &FilePath| self.0.get(&path.sibling(name.as_str()));
        let mut song = self.open(path).await?;

        match read_cover(&mut song, index, find).await {
            Ok(Some(Cover::Picture(picture))) => show_picture(&picture).await,
            // The page stands still while the song is loaded.
            Ok(Some(Cover::Scene(_)) | None) => {}
            Err(error) => tracing::warn!("the picture of the song is left out: {error:#}"),
        }

        song.add(read_all(song.chart_files(index, find)?).await?);

        Ok(song.load(index)?)
    }

    async fn open(&self, path: &FilePath) -> anyhow::Result<Song> {
        let find = |name: &FilePath| self.0.get(&path.sibling(name.as_str()));
        let files = ryg_loader::song_files(path.file_name(), &self.0[path], find)?;

        Ok(Song::open(read_all(files).await?)?)
    }
}

async fn read_cover<'a>(song: &mut Song, index: usize, find: impl Fn(&FilePath) -> Option<&'a File>) -> anyhow::Result<Option<Cover>> {
    song.add(read_all(song.cover_files(index, find)?).await?);

    Ok(song.cover(index)?)
}

/// The files of an input element, with their paths relative to the parent of the picked folder. The path of a file picked by itself is its name.
pub fn from_input(list: &FileList) -> impl Iterator<Item = (String, File)> {
    (0..list.length()).filter_map(|index| list.get(index)).map(|file| {
        // Not in web-sys, as it comes from a specification that is only a draft.
        let path = Reflect::get(&file, &"webkitRelativePath".into()).ok().and_then(|path| path.as_string());

        (path.filter(|path| !path.is_empty()).unwrap_or_else(|| file.name()), file)
    })
}

/// The files that `droppedFiles` has returned.
pub fn from_drop(files: &Array) -> impl Iterator<Item = (String, File)> {
    files.iter().filter_map(|pair| {
        let pair = pair.unchecked_into::<Array>();

        Some((pair.get(0).as_string()?, pair.get(1).dyn_into().ok()?))
    })
}

/// Reads whole files, and keeps their order.
async fn read_all(files: Vec<(FilePath, &File)>) -> anyhow::Result<Vec<(FilePath, Arc<[u8]>)>> {
    let reads = stream::iter(files).map(async |(path, file)| anyhow::Ok((path, read(file).await?.into())));

    reads.buffered(CONCURRENT_READS).try_collect().await
}

pub async fn read(file: &File) -> anyhow::Result<Vec<u8>> {
    let buffer = JsFuture::from(file.array_buffer()).await.map_err(|error| {
        let error = error.unchecked_into::<Error>();
        anyhow!("cannot read {}: {}", file.name(), error.message())
    })?;

    Ok(Uint8Array::new(&buffer).to_vec())
}
