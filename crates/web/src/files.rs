use std::{
    collections::{BTreeMap, HashMap},
    io::Cursor,
};

use anyhow::{Context, anyhow};
use futures_util::{StreamExt, TryStreamExt, stream};
use js_sys::{Array, Error, Reflect, Uint8Array};
use ryg_chart::{Chart, ChartInfo};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, FileList};

/// How many files are read at the same time.
pub const CONCURRENT_READS: usize = 8;

/// Files the player has picked, by their path in lowercase. Nothing is read from the disk until it is needed.
#[derive(Clone, Default)]
pub struct PickedFiles(BTreeMap<String, File>);

impl PickedFiles {
    /// Adds files with their paths, and returns the paths of those that may contain charts and are new. A file takes the place of one with the same path.
    pub fn add(&mut self, files: impl IntoIterator<Item = (String, File)>) -> Vec<String> {
        let mut chart_files = Vec::new();
        for (path, file) in files {
            let path = key(&path);
            let is_new = self.0.insert(path.clone(), file).is_none();
            if is_new && ryg_loader::is_chart_file(&path) {
                chart_files.push(path);
            }
        }

        chart_files
    }

    /// Describes the charts in the file at `path`.
    pub async fn scan(&self, path: &str) -> anyhow::Result<Vec<ChartInfo>> {
        let file = &self.0[path];
        let needed = ryg_loader::files_to_scan(&file.name(), |name| self.find(path, name))?;
        let files: HashMap<_, _> = read_all(needed).await?;

        Ok(ryg_loader::scan(
            &file.name(),
            Cursor::new(read(file).await?),
            files.into_iter().map(|(name, data)| (name, Cursor::new(data))).collect(),
        )?)
    }

    /// Reads the file at `path` and those it needs, and parses the chart with an index in it.
    pub async fn load(&self, path: &str, index: usize) -> anyhow::Result<Chart> {
        let file = &self.0[path];
        let data = read(file).await?;
        let needed = ryg_loader::files_to_load(&file.name(), &data, |name| self.find(path, name))?;
        let files = read_all(needed).await?;
        let charts = ryg_loader::load(&file.name(), &data, &files)?;

        charts.into_iter().nth(index).context("the file has changed since it was added")
    }

    /// Looks up a file by its path relative to the chart file at `path`.
    fn find(&self, path: &str, name: &str) -> Option<&File> {
        let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);

        self.0.get(&key(&format!("{directory}/{name}")))
    }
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

fn key(path: &str) -> String {
    ryg_loader::path_components(path).collect::<Vec<_>>().join("/")
}

async fn read_all<T: From<Vec<u8>>>(files: HashMap<String, &File>) -> anyhow::Result<HashMap<String, T>> {
    let reads = stream::iter(files).map(async |(name, file)| anyhow::Ok((name, read(file).await?.into())));

    reads.buffer_unordered(CONCURRENT_READS).try_collect().await
}

pub async fn read(file: &File) -> anyhow::Result<Vec<u8>> {
    let buffer = JsFuture::from(file.array_buffer()).await.map_err(|error| {
        let error = error.unchecked_into::<Error>();
        anyhow!("cannot read {}: {}", file.name(), error.message())
    })?;

    Ok(Uint8Array::new(&buffer).to_vec())
}
