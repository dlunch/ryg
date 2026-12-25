use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Termination,
};

use anyhow::{Context, bail};
use clap::Parser;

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
    /// SoundFont (.sf2) file, needed by charts that use MIDI sounds
    #[arg(long)]
    soundfont: Option<PathBuf>,
}

fn main() -> anyhow::Result<impl Termination> {
    let args = Args::parse();
    if !(0.0..=1.0).contains(&args.volume) {
        bail!("--volume must be between 0 and 1");
    }
    if !args.speed.is_finite() || args.speed <= 0.0 {
        bail!("--speed must be a positive number");
    }

    let data = fs::read(&args.file).with_context(|| format!("cannot read {}", args.file.display()))?;
    let file_name = args.file.file_name().context("chart path has no file name")?.to_string_lossy();
    // `join` keeps this a valid path for a bare file name, whose parent is empty.
    let directory = Path::new(".").join(args.file.parent().context("chart path has no directory")?);
    let mut charts = ryg_loader::load(&file_name, &data, &|name| read_file(&directory, name))?;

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
        speed: args.speed,
        volume: args.volume,
        soundfont,
    };

    Ok(ryg_app::run(chart, options)?)
}

/// Reads `name`, a path relative to `directory` as written in a chart. Charts are authored on case-insensitive file systems,
/// so each component is looked up in the directory listing without regard to case. Charts are downloaded content; as a listing
/// has neither `..` nor absolute paths, the names in them cannot lead out of `directory`.
fn read_file(directory: &Path, name: &str) -> io::Result<Vec<u8>> {
    let mut path = directory.to_path_buf();
    for component in name.split(['/', '\\']).filter(|component| !component.is_empty() && *component != ".") {
        let component = component.to_lowercase();
        let entry = fs::read_dir(&path)?
            .filter_map(Result::ok)
            .find(|entry| entry.file_name().to_string_lossy().to_lowercase() == component)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{name} not found")))?;
        path = entry.path();
    }

    fs::read(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_reads_files_of_its_own_directory_only() {
        let root = std::env::temp_dir().join(format!("ryg-read-file-{}", std::process::id()));
        let song = root.join("song");
        fs::create_dir_all(song.join("Sounds")).unwrap();
        fs::write(song.join("Sounds/Kick.WAV"), "kick").unwrap();
        fs::write(root.join("secret.wav"), "secret").unwrap();
        let absolute = root.join("secret.wav");

        let found = read_file(&song, "sounds\\kick.wav");
        let refused = ["../secret.wav", absolute.to_str().unwrap()].map(|name| read_file(&song, name));
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(found.unwrap(), b"kick");
        for result in refused {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
        }
    }
}
