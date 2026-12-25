//! What scans of earlier starts have found out, for files that are still the same. It is one file in the cache directory of the user, which is
//! written next to the old one and then takes its place, so that there is never half of it. One that cannot be read counts as empty.

use std::{
    collections::HashMap,
    env, fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::Context;
use ryg_chart::ChartInfo;
use serde::{Deserialize, Serialize};

/// Tells whether a file has changed.
#[derive(PartialEq, Serialize, Deserialize)]
pub struct Stamp {
    size: u64,
    modified: SystemTime,
}

impl Stamp {
    pub fn of(file: &Path) -> io::Result<Self> {
        let metadata = fs::metadata(file)?;

        Ok(Self {
            size: metadata.len(),
            modified: metadata.modified()?,
        })
    }
}

#[derive(Serialize, Deserialize)]
pub struct Scan {
    /// Of the chart file and the others that were read.
    pub stamps: Vec<Stamp>,
    pub charts: Vec<ChartInfo>,
}

pub struct ScanCache {
    file: PathBuf,
    /// Of this program, as another build may find something else in the same files, or store it differently.
    program: Stamp,
    /// By absolute path.
    scans: HashMap<String, Scan>,
}

impl ScanCache {
    pub fn load(file: PathBuf) -> io::Result<Self> {
        let program = Stamp::of(&env::current_exe()?)?;
        let stored: Option<(Stamp, _)> = fs::read_to_string(&file).ok().and_then(|text| ron::from_str(&text).ok());
        let scans = stored.filter(|(stamp, _)| *stamp == program).map(|(_, scans)| scans).unwrap_or_default();

        Ok(Self { file, program, scans })
    }

    /// The charts in `file` if it and the others that were read have not changed.
    pub fn find(&self, file: &Path, stamps: &[Stamp]) -> Option<&[ChartInfo]> {
        let scan = self.scans.get(&key(file)?)?;

        (scan.stamps == stamps).then_some(&scan.charts)
    }

    /// Stores `scans` as all there is in `paths`, and what is known of other places.
    pub fn save(&self, paths: &[PathBuf], scans: &[(PathBuf, Scan)]) -> anyhow::Result<()> {
        let scanned: Vec<_> = paths.iter().filter_map(|path| key(path)).collect();
        let others = self
            .scans
            .iter()
            .filter(|(file, _)| !scanned.iter().any(|path| Path::new(file).starts_with(path)));
        let others = others.map(|(file, scan)| (file.clone(), scan));
        let all: HashMap<_, _> = others.chain(scans.iter().filter_map(|(file, scan)| Some((key(file)?, scan)))).collect();

        fs::create_dir_all(self.file.parent().context("the cache has no directory")?)?;
        let new_file = self.file.with_extension("new");
        fs::write(&new_file, ron::to_string(&(&self.program, all))?)?;

        Ok(fs::rename(new_file, &self.file)?)
    }
}

/// `None` if the path is not Unicode. Such files are scanned every time.
fn key(path: &Path) -> Option<String> {
    std::path::absolute(path).ok()?.into_os_string().into_string().ok()
}

#[cfg(test)]
mod tests {
    use std::slice;

    use super::*;

    fn scan(file: &Path) -> Scan {
        let info = ChartInfo {
            title: "舞姫 \"buki\"".into(),
            artist: String::new(),
            name: String::new(),
            level: Some(5),
            lane_count: 8,
            note_count: None,
            bpm: 185.1 + 0.02,
        };

        Scan {
            stamps: vec![Stamp::of(file).unwrap()],
            charts: vec![info],
        }
    }

    #[test]
    fn scans_are_found_until_their_file_changes() {
        let root = env::temp_dir().join(format!("ryg-scan-cache-{}", std::process::id()));
        let [songs, more] = ["songs", "more"].map(|name| root.join(name));
        let [kept, changed, removed] = [more.join("kept.bms"), songs.join("changed.bms"), songs.join("removed.bms")];
        fs::create_dir_all(&songs).unwrap();
        fs::create_dir_all(&more).unwrap();
        for file in [&kept, &changed, &removed] {
            fs::write(file, "chart").unwrap();
        }
        let load = || ScanCache::load(root.join("cache/scans.ron")).unwrap();
        let find = |cache: &ScanCache, file: &Path| {
            cache
                .find(file, &[Stamp::of(file).unwrap()])
                .map(|charts| (charts[0].title.clone(), charts[0].bpm))
        };

        load().save(&[more], &[(kept.clone(), scan(&kept))]).unwrap();
        load()
            .save(
                slice::from_ref(&songs),
                &[(changed.clone(), scan(&changed)), (removed.clone(), scan(&removed))],
            )
            .unwrap();
        let cache = load();
        let found = [&kept, &changed, &removed].map(|file| find(&cache, file));
        cache.save(&[songs], &[(changed.clone(), scan(&changed))]).unwrap();
        fs::write(&changed, "longer chart").unwrap();
        let cache = load();
        let found_later = [&kept, &changed, &removed].map(|file| find(&cache, file).is_some());
        fs::write(root.join("cache/scans.ron"), "((size: 1").unwrap();
        let found_in_damaged = find(&load(), &kept);
        fs::remove_dir_all(&root).unwrap();

        for scan in found {
            assert_eq!(scan.unwrap(), ("舞姫 \"buki\"".to_owned(), 185.1 + 0.02));
        }
        assert_eq!(found_later, [true, false, false]);
        assert_eq!(found_in_damaged, None);
    }
}
