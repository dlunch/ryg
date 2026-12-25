use std::collections::BTreeMap;

use anyhow::anyhow;
use futures_util::{StreamExt, TryStreamExt, stream};
use js_sys::{Error, Reflect, Uint8Array};
use ryg_chart::Chart;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, FileList};

/// How many files are read at the same time.
const CONCURRENT_READS: usize = 8;

/// Files the player has picked, by their path in lowercase. Nothing is read from the disk until it is needed.
#[derive(Default)]
pub struct PickedFiles(BTreeMap<String, File>);

impl PickedFiles {
    pub fn new(list: &FileList) -> Self {
        let files = (0..list.length()).filter_map(|index| list.get(index));

        Self(files.map(|file| (key(&display_path(&file)), file)).collect())
    }

    /// The files that may contain charts: the path to load each by, and the path to show.
    pub fn chart_files(&self) -> impl Iterator<Item = (&str, String)> {
        self.0
            .iter()
            .filter(|(path, _)| ryg_loader::is_chart_file(path))
            .map(|(path, file)| (path.as_str(), display_path(file)))
    }

    /// Reads the file at `path` and those it needs, and parses the charts in it.
    pub async fn load(&self, path: &str) -> anyhow::Result<Vec<Chart>> {
        let file = &self.0[path];
        let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
        let data = read(file).await?;

        let needed = ryg_loader::files_to_load(&file.name(), &data, |name| self.0.get(&key(&format!("{directory}/{name}"))))?;
        let reads = stream::iter(needed).map(async |(name, file)| anyhow::Ok((name, read(file).await?.into())));
        let files = reads.buffer_unordered(CONCURRENT_READS).try_collect().await?;

        Ok(ryg_loader::load(&file.name(), &data, &files)?)
    }
}

/// Relative to the parent of the picked folder, or just the name of a file picked by itself.
fn display_path(file: &File) -> String {
    // Not in web-sys, as it comes from a specification that is only a draft.
    let path = Reflect::get(file, &"webkitRelativePath".into()).ok().and_then(|path| path.as_string());

    path.filter(|path| !path.is_empty()).unwrap_or_else(|| file.name())
}

fn key(path: &str) -> String {
    ryg_loader::path_components(path).collect::<Vec<_>>().join("/")
}

pub async fn read(file: &File) -> anyhow::Result<Vec<u8>> {
    let buffer = JsFuture::from(file.array_buffer()).await.map_err(|error| {
        let error = error.unchecked_into::<Error>();
        anyhow!("cannot read {}: {}", file.name(), error.message())
    })?;

    Ok(Uint8Array::new(&buffer).to_vec())
}
