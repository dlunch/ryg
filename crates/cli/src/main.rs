use std::{
    fs,
    path::{Path, PathBuf},
    process::Termination,
};

use anyhow::{Context, bail};
use clap::Parser;
use futures_util::{StreamExt, TryStreamExt, stream};
use ryg_chart::Chart;
use tokio::runtime;

/// How many files are read at the same time. On a network drive, more made no difference.
const CONCURRENT_READS: usize = 8;

/// Plays a rhythm game chart with the keyboard.
#[derive(Parser)]
struct Args {
    /// Chart file to play
    file: PathBuf,
    /// Which of the charts in the file to play, by its listed index
    #[arg(long, default_value_t = 0)]
    chart: usize,
    /// Let the game play the chart by itself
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
    ryg_app::init_logging();

    let args = Args::parse();
    if !(0.0..=1.0).contains(&args.volume) {
        bail!("--volume must be between 0 and 1");
    }
    if !ryg_app::SPEEDS.contains(&args.speed) {
        bail!("--speed must be between {} and {}", ryg_app::SPEEDS.start(), ryg_app::SPEEDS.end());
    }

    // winit takes the main thread later on, so the runtime only lives as long as there are files to read.
    let mut charts = runtime::Builder::new_current_thread().build()?.block_on(load_charts(&args.file))?;

    for (index, chart) in charts.iter().enumerate() {
        println!("{index}: {chart} {} lanes, {} notes", chart.lane_count, chart.notes.len());
    }
    if args.chart >= charts.len() {
        bail!("--chart {} is out of range: the file has {} chart(s)", args.chart, charts.len());
    }
    let chart = charts.swap_remove(args.chart);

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
        soundfont,
    };

    Ok(ryg_app::run(chart, options)?)
}

async fn load_charts(file: &Path) -> anyhow::Result<Vec<Chart>> {
    let data = tokio::fs::read(file).await.with_context(|| format!("cannot read {}", file.display()))?;
    let file_name = file.file_name().context("chart path has no file name")?.to_string_lossy();
    // `join` keeps this a valid path for a bare file name, whose parent is empty.
    let directory = Path::new(".").join(file.parent().context("chart path has no directory")?);

    let needed = ryg_loader::files_to_load(&file_name, &data, |name| find_file(&directory, name))?;
    let reads = stream::iter(needed).map(async |(name, path)| {
        let content = tokio::fs::read(&path).await.with_context(|| format!("cannot read {}", path.display()))?;
        anyhow::Ok((name, content.into()))
    });
    let files = reads.buffer_unordered(CONCURRENT_READS).try_collect().await?;

    Ok(ryg_loader::load(&file_name, &data, &files)?)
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
