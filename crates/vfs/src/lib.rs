//! The files of a song by path, wherever each comes from.

use std::{cmp::Ordering, collections::BTreeMap, error, fmt, sync::Arc};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} is missing")]
    Missing(FilePath),
    #[error("cannot read {path}: {reason}")]
    Unreadable { path: FilePath, reason: ReadError },
}

pub type ReadError = Box<dyn error::Error + Send + Sync>;

/// The place of a file, relative to the root of a `Vfs`.
///
/// Charts are authored on case-insensitive file systems, so paths that differ in case only are equal. `..` is a name like any other, which no file
/// has, so that a path does not lead out of the root.
#[derive(Clone, Debug)]
pub struct FilePath(String);

impl FilePath {
    /// The directories and the file that the path leads through, in lowercase.
    pub fn components(&self) -> impl Iterator<Item = String> {
        self.0.split('/').map(str::to_lowercase)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn directory(&self) -> Self {
        Self(self.0.rsplit_once('/').map_or("", |(directory, _)| directory).into())
    }

    pub fn file_name(&self) -> &str {
        self.0.rsplit_once('/').map_or(&self.0, |(_, name)| name)
    }

    /// In lowercase, and empty if there is none.
    pub fn extension(&self) -> String {
        self.file_name().rsplit_once('.').map_or("", |(_, extension)| extension).to_lowercase()
    }

    pub fn with_extension(&self, extension: &str) -> Self {
        let name = self.file_name();
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);

        self.sibling(&format!("{stem}.{extension}"))
    }

    /// The path of what is called `name` in the file at this path.
    pub fn sibling(&self, name: &str) -> Self {
        format!("{}/{name}", self.directory()).as_str().into()
    }
}

/// Takes both kinds of separators.
impl From<&str> for FilePath {
    fn from(path: &str) -> Self {
        let components = path.split(['/', '\\']).filter(|component| !matches!(*component, "" | "."));

        Self(components.collect::<Vec<_>>().join("/"))
    }
}

impl fmt::Display for FilePath {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Ord for FilePath {
    fn cmp(&self, other: &Self) -> Ordering {
        self.components().cmp(other.components())
    }
}

impl PartialOrd for FilePath {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for FilePath {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for FilePath {}

/// What a `Vfs` gets the contents of a file from.
pub trait File {
    fn read(&self) -> Result<Arc<[u8]>, ReadError>;
}

/// Contents that are there already.
impl File for Arc<[u8]> {
    fn read(&self) -> Result<Arc<[u8]>, ReadError> {
        Ok(self.clone())
    }
}

#[derive(Default)]
pub struct Vfs(BTreeMap<FilePath, Box<dyn File>>);

impl Vfs {
    /// Puts a file at `path`, in place of the one that is there.
    pub fn insert(&mut self, path: FilePath, file: impl File + 'static) {
        // The map would keep the old spelling of the path.
        self.0.remove(&path);
        self.0.insert(path, Box::new(file));
    }

    pub fn paths(&self) -> impl Iterator<Item = &FilePath> {
        self.0.keys()
    }

    /// The file is read each time. The caller keeps what it needs again.
    pub fn read(&self, path: &FilePath) -> Result<Arc<[u8]>, Error> {
        let file = self.0.get(path).ok_or_else(|| Error::Missing(path.clone()))?;

        file.read().map_err(|reason| Error::Unreadable { path: path.clone(), reason })
    }

    pub fn contains(&self, path: &FilePath) -> bool {
        self.0.contains_key(path)
    }

    /// The first of `paths` that has a file, or just the first if none has.
    pub fn existing<'a>(&self, paths: &'a [FilePath]) -> &'a FilePath {
        paths.iter().find(|path| self.contains(path)).unwrap_or(&paths[0])
    }
}
