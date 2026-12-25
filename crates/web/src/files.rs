use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    io,
};

use anyhow::anyhow;
use js_sys::{Error, Reflect, Uint8Array};
use ryg_chart::Chart;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, FileList};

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

    /// Parses the charts in the file at `path`.
    ///
    /// Parsers read the files they need synchronously, which a browser cannot do, and only they know which ones. So they are
    /// told that a file is missing when it has not been read yet, and run again once every file they asked for has been.
    pub async fn load(&self, path: &str) -> anyhow::Result<Vec<Chart>> {
        let file = &self.0[path];
        let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
        let data = read(file).await?;

        let mut contents = HashMap::new();
        loop {
            let unread = RefCell::new(HashSet::new());
            let result = ryg_loader::load(&file.name(), &data, &|name| {
                let path = key(&format!("{directory}/{name}"));
                if let Some(content) = contents.get(&path) {
                    return Ok(Vec::clone(content));
                }
                if self.0.contains_key(&path) {
                    unread.borrow_mut().insert(path);
                }
                Err(io::Error::new(io::ErrorKind::NotFound, "it is not among the picked files"))
            });
            let unread = unread.into_inner();
            if unread.is_empty() {
                return Ok(result?);
            }
            for path in unread {
                let content = read(&self.0[&path]).await?;
                contents.insert(path, content);
            }
        }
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
