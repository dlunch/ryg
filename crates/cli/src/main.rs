use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Termination,
    sync::mpsc::{self, Receiver},
    thread,
};

use anyhow::{Context, bail};
use clap::Parser;
use futures_util::{StreamExt, TryStreamExt, stream};
use ryg_app::{Cover, Library, ListedChart};
use ryg_chart::{Chart, ChartInfo};
use ryg_loader::Picture;
use tokio::{
    runtime::{self, Runtime},
    task::spawn_blocking,
};

/// How many files are read at the same time. On a network drive, more made no difference.
const CONCURRENT_READS: usize = 8;

/// Plays rhythm game charts with the keyboard.
#[derive(Parser)]
struct Args {
    /// Folders to choose songs from, or a single chart file to play at once
    #[arg(required = true)]
    paths: Vec<PathBuf>,
    /// Which of the charts in a single chart file to play, by its listed index [default: 0]
    #[arg(long)]
    chart: Option<usize>,
    /// Let the game play by itself
    #[arg(long)]
    autoplay: bool,
    /// Scroll speed multiplier
    #[arg(long, default_value_t = 1.0)]
    speed: f32,
    /// Master volume, 0 to 1
    #[arg(long, default_value_t = 1.0)]
    volume: f32,
    /// SoundFont (.sf2) file to play MIDI sounds with instead of the built-in one
    #[arg(long)]
    soundfont: Option<PathBuf>,
}

fn main() -> anyhow::Result<impl Termination> {
    // By default glibc soon keeps the memory of decoded sounds for itself when a song ends, some hundred megabytes of it after a few songs.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: nothing else runs yet that could allocate at the same time.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
    }
    ryg_app::init_logging();

    let args = Args::parse();
    if !(0.0..=1.0).contains(&args.volume) {
        bail!("--volume must be between 0 and 1");
    }
    if !ryg_app::SPEEDS.contains(&args.speed) {
        bail!("--speed must be between {} and {}", ryg_app::SPEEDS.start(), ryg_app::SPEEDS.end());
    }

    let soundfont = args
        .soundfont
        .map(|path| fs::read(&path).with_context(|| format!("cannot read {}", path.display())))
        .transpose()?;
    let options = ryg_app::Options {
        autoplay: args.autoplay,
        settings: ryg_app::Settings {
            speed: args.speed,
            volume: args.volume,
        },
        soundfont: soundfont.map(Into::into),
    };

    if let [file] = args.paths.as_slice()
        && !file.is_dir()
    {
        let mut infos = scan(file).with_context(|| format!("cannot read {}", file.display()))?;
        for (index, info) in infos.iter().enumerate() {
            println!("{index}: {info} {} lanes", info.lane_count);
        }
        let index = args.chart.unwrap_or(0);
        if index >= infos.len() {
            bail!("--chart {index} is out of range: the file has {} chart(s)", infos.len());
        }

        return ryg_app::run(ListedChart::new(file.clone(), index, infos.swap_remove(index)), load_chart, options);
    }

    if args.chart.is_some() {
        bail!("--chart needs a single chart file");
    }
    if let Some(path) = args.paths.iter().find(|path| !path.exists()) {
        bail!("{} does not exist", path.display());
    }
    let library = Library {
        charts: find_charts(args.paths)?,
        load: load_chart,
    };

    Ok(ryg_app::run_list(library, options)?)
}

/// For reading files only. winit takes the main thread, so it must not be kept there.
fn file_runtime() -> io::Result<Runtime> {
    runtime::Builder::new_current_thread().build()
}

/// Scans the files in and below `paths` on a thread of its own.
fn find_charts(paths: Vec<PathBuf>) -> io::Result<Receiver<ListedChart>> {
    let (sender, charts) = mpsc::channel();
    let runtime = file_runtime()?;
    thread::spawn(move || {
        let files = paths.iter().flat_map(|path| ryg_loader::find_chart_files(path));
        let scans = stream::iter(files).map(async |file| {
            let file = file?;
            let infos = spawn_blocking({
                let file = file.clone();
                move || scan(&file)
            });
            let infos = infos.await?.with_context(|| format!("{} is left out", file.display()))?;
            anyhow::Ok((file, infos))
        });
        runtime.block_on(scans.buffer_unordered(CONCURRENT_READS).for_each(async |result| match result {
            Ok((file, infos)) => {
                for (index, info) in infos.into_iter().enumerate() {
                    // Fails when the game has ended, and with it soon this thread.
                    let _ = sender.send(ListedChart::new(file.clone(), index, info));
                }
            }
            Err(error) => tracing::warn!("{error:#}"),
        }));
    });

    Ok(charts)
}

fn scan(file: &Path) -> anyhow::Result<Vec<ChartInfo>> {
    let (file_name, directory) = split(file)?;
    let needed = ryg_loader::files_to_scan(&file_name, |name| find_file(&directory, name))?;
    let files = needed.into_iter().map(|(name, path)| Ok((name, File::open(path)?)));

    Ok(ryg_loader::scan(&file_name, File::open(file)?, files.collect::<io::Result<_>>()?)?)
}

fn load_chart(file: &Path, index: usize, show: &dyn Fn(Cover)) -> anyhow::Result<Chart> {
    let charts = file_runtime()?.block_on(load_charts(file, index, show))?;

    charts.into_iter().nth(index).context("the file has changed since it was scanned")
}

/// The name of a chart file, and the directory of the files it needs.
fn split(file: &Path) -> anyhow::Result<(String, PathBuf)> {
    let file_name = file.file_name().context("chart path has no file name")?.to_string_lossy().into_owned();
    // `join` keeps this a valid path for a bare file name, whose parent is empty.
    let directory = Path::new(".").join(file.parent().context("chart path has no directory")?);

    Ok((file_name, directory))
}

/// Shows the cover for the chart with an index.
async fn load_charts(file: &Path, index: usize, show: &dyn Fn(Cover)) -> anyhow::Result<Vec<Chart>> {
    let data = read(file).await?;
    let (file_name, directory) = split(file)?;
    let find = |name: &str| find_file(&directory, name);

    match read_picture(&file_name, &data, find).await {
        Ok(Some(picture)) => show(Cover::Picture(picture)),
        Ok(None) => {}
        Err(error) => tracing::warn!("the picture of the song is left out: {error:#}"),
    }

    let needed = ryg_loader::files_to_load(&file_name, &data, find)?;
    let reads = stream::iter(needed).map(async |(name, path)| anyhow::Ok((name, read(&path).await?.into())));
    let files = reads.buffer_unordered(CONCURRENT_READS).try_collect().await?;

    match ryg_loader::loading_scene(&file_name, &data, &files, index) {
        Ok(Some(scene)) => show(Cover::Scene(scene)),
        Ok(None) => {}
        Err(error) => tracing::warn!("the loading scene is left out: {error}"),
    }

    Ok(ryg_loader::load(&file_name, &data, &files)?)
}

async fn read_picture(file_name: &str, data: &[u8], find: impl Fn(&str) -> Option<PathBuf>) -> anyhow::Result<Option<Vec<u8>>> {
    Ok(match ryg_loader::picture(file_name, data, find)? {
        Some(Picture::Contents(contents)) => Some(contents),
        Some(Picture::File(path)) => Some(read(&path).await?),
        None => None,
    })
}

async fn read(path: &Path) -> anyhow::Result<Vec<u8>> {
    tokio::fs::read(path).await.with_context(|| format!("cannot read {}", path.display()))
}

/// Finds `name`, a path relative to `directory` as written in a chart. Charts are downloaded content; as each component is
/// looked up in a directory listing, which has neither `..` nor absolute paths, the names in them cannot lead out of
/// `directory`.
fn find_file(directory: &Path, name: &str) -> Option<PathBuf> {
    let mut path = directory.to_path_buf();
    for component in ryg_loader::path_components(name) {
        let entry = fs::read_dir(&path)
            .ok()?
            .filter_map(Result::ok)
            .find(|entry| entry.file_name().to_string_lossy().to_lowercase() == component)?;
        path = entry.path();
    }

    Some(path).filter(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_finds_files_of_its_own_directory_only() {
        let root = std::env::temp_dir().join(format!("ryg-find-file-{}", std::process::id()));
        let song = root.join("song");
        fs::create_dir_all(song.join("Sounds")).unwrap();
        fs::write(song.join("Sounds/Kick.WAV"), "kick").unwrap();
        fs::write(root.join("secret.wav"), "secret").unwrap();
        let absolute = root.join("secret.wav");

        let found = find_file(&song, "sounds\\kick.wav");
        let refused = ["../secret.wav", absolute.to_str().unwrap()].map(|name| find_file(&song, name));
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(found, Some(song.join("Sounds/Kick.WAV")));
        assert_eq!(refused, [None, None]);
    }
}
