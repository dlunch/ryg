//! Loads the songs that are chosen, each on a thread of its own, and shows what is known of a song meanwhile.

use std::{
    io::Cursor,
    panic::{self, AssertUnwindSafe},
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

use anyhow::anyhow;
use bevy::{asset::RenderAssetUsages, prelude::*, sprite::Anchor, text::TextBounds};
use image::{ImageReader, ImageResult, Limits};
use ryg_chart::{Chart, ChartInfo};
use ryg_session::Settings;

use crate::{Act, DETAIL_COLOR, Game, ListedChart, Options, Screen, Stage, WINDOW_SIZE, title_font};

/// At the top of the window. Where the picture is does not depend on the texts below it, nor on whether there is one.
const PICTURE_AREA: Vec2 = Vec2::new(WINDOW_SIZE.x, 450.0);
const TEXT_AREA: Vec2 = Vec2::new(560.0, 180.0);
const TEXT_TOP: f32 = WINDOW_SIZE.y / 2.0 - PICTURE_AREA.y - 24.0;
const HINT_Y: f32 = 30.0 - WINDOW_SIZE.y / 2.0;
/// In pixels. Textures may be this large wherever wgpu runs on a desktop.
const MAX_PICTURE_SIZE: u32 = 8192;

/// Loads the chart with an index from a file. If its song has a picture, passes the contents of the image file to the function
/// before anything that takes long.
pub type LoadChart = fn(&Path, usize, &dyn Fn(Vec<u8>)) -> anyhow::Result<Chart>;

/// A song that is being loaded.
pub struct Loading {
    info: ChartInfo,
    /// The contents of an image file, from when they have been read until they are drawn.
    picture: Mutex<Option<Vec<u8>>>,
}

#[derive(Resource)]
pub struct LoadingSong(pub Arc<Loading>);

pub struct Loader {
    pub load: LoadChart,
    pub options: Options,
    pub stage: Stage,
}

impl Loader {
    /// Loads a chart and plays it, unless the player leaves before.
    pub fn play(&self, chart: &ListedChart, settings: Settings) {
        let loading = Arc::new(Loading {
            info: chart.info.clone(),
            picture: Mutex::default(),
        });
        *self.stage.lock().expect("a panic ends the game") = Act::Loading(loading.clone());

        let load = self.load;
        let (file, index) = (chart.file.clone(), chart.index);
        let options = Options {
            settings,
            ..self.options.clone()
        };
        let stage = self.stage.clone();
        thread::spawn(move || {
            let show_picture = |picture| *loading.picture.lock().expect("nothing panics with it") = Some(picture);
            let load = || Ok(Game::new(load(&file, index, &show_picture)?, &options)?);
            let game = panic::catch_unwind(AssertUnwindSafe(load)).unwrap_or_else(|_| Err(anyhow!("the song cannot be loaded")));

            put_on(&stage, &loading, game);
        });
    }
}

/// Goes on from `loading` with the song that has been loaded. The player may have left meanwhile, and even chosen another song.
fn put_on(stage: &Stage, loading: &Arc<Loading>, game: anyhow::Result<Game>) {
    let mut act = stage.lock().expect("a panic ends the game");
    if !matches!(&*act, Act::Loading(current) if Arc::ptr_eq(current, loading)) {
        return;
    }
    let started = game.and_then(|game| {
        game.session.start()?;
        Ok(game)
    });
    *act = match started {
        Ok(game) => Act::Playing(game.into()),
        Err(error) => Act::Failed(error),
    };
}

pub fn add_to(app: &mut App) {
    app.add_systems(OnEnter(Screen::Loading), spawn)
        .add_systems(Update, show_picture.run_if(in_state(Screen::Loading)));
}

fn spawn(mut commands: Commands, song: Res<LoadingSong>) {
    let info = &song.0.info;
    let mut lines = vec![(info.title.clone(), 28.0, Color::WHITE)];
    if !info.artist.is_empty() {
        lines.push((format!("\n{}", info.artist), 18.0, DETAIL_COLOR));
    }
    lines.push((format!("\n{}  {}K", info.name, info.lane_count), 18.0, DETAIL_COLOR));
    let style = |font_size, color| {
        let font = TextFont {
            font: title_font(),
            ..TextFont::from_font_size(font_size)
        };
        (font, TextColor(color))
    };

    commands
        .spawn((
            DespawnOnExit(Screen::Loading),
            Text2d::default(),
            TextLayout::justify(Justify::Center),
            TextBounds::from(TEXT_AREA),
            Anchor::TOP_CENTER,
            Transform::from_xyz(0.0, TEXT_TOP, 0.0),
        ))
        .with_children(|text| {
            for (line, font_size, color) in lines {
                text.spawn((TextSpan(line), style(font_size, color)));
            }
        });
    commands.spawn((
        DespawnOnExit(Screen::Loading),
        Text2d::new("LOADING...  ESC TO LEAVE"),
        style(16.0, DETAIL_COLOR),
        Transform::from_xyz(0.0, HINT_Y, 0.0),
    ));
}

/// Draws the picture once it has been read.
fn show_picture(mut commands: Commands, song: Res<LoadingSong>, mut images: ResMut<Assets<Image>>) {
    let Some(data) = song.0.picture.lock().expect("nothing panics with it").take() else {
        return;
    };
    let image = match decode(&data) {
        Ok(image) => image,
        Err(error) => {
            warn!("the picture of the song is left out: {error}");
            return;
        }
    };

    let size = image.size_f32();
    commands.spawn((
        DespawnOnExit(Screen::Loading),
        Sprite {
            custom_size: Some(size * (PICTURE_AREA / size).min_element()),
            image: images.add(image),
            ..default()
        },
        Transform::from_xyz(0.0, (WINDOW_SIZE.y - PICTURE_AREA.y) / 2.0, 0.0),
    ));
}

/// Detects the format from the contents, as the names of files are not reliable.
fn decode(data: &[u8]) -> ImageResult<Image> {
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_PICTURE_SIZE);
    limits.max_image_height = Some(MAX_PICTURE_SIZE);
    reader.limits(limits);

    Ok(Image::from_dynamic(reader.decode()?, true, RenderAssetUsages::RENDER_WORLD))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loading() -> Arc<Loading> {
        Arc::new(Loading {
            info: ChartInfo {
                title: String::new(),
                artist: String::new(),
                name: String::new(),
                level: None,
                lane_count: 7,
                note_count: None,
                bpm: 120.0,
            },
            picture: Mutex::default(),
        })
    }

    #[test]
    fn song_that_the_player_has_left_does_not_come_back() {
        let (left, chosen) = (loading(), loading());
        let stage = Stage::default();

        put_on(&stage, &left, Err(anyhow!("broken")));
        assert!(matches!(*stage.lock().unwrap(), Act::Choosing));

        *stage.lock().unwrap() = Act::Loading(chosen.clone());
        put_on(&stage, &left, Err(anyhow!("broken")));
        assert!(matches!(*stage.lock().unwrap(), Act::Loading(_)));

        put_on(&stage, &chosen, Err(anyhow!("broken")));
        assert!(matches!(*stage.lock().unwrap(), Act::Failed(_)));
    }
}
