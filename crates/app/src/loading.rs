//! Loads the songs that are chosen, each on a thread of its own, and shows what is known of a song meanwhile.

use std::{
    panic::{self, AssertUnwindSafe},
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

use anyhow::anyhow;
use bevy::{asset::RenderAssetUsages, prelude::*, sprite::Anchor, text::TextBounds};
use ryg_animation::{Animation, Decoder};
use ryg_chart::{Chart, ChartInfo};
use ryg_loader::Cover;
use ryg_session::Settings;

use crate::{
    Act, DETAIL_COLOR, Game, ListedChart, Options, Screen, Stage, WINDOW_SIZE,
    animation::{self, AnimationMaterial, Playback},
    image_source::ImageSource,
    title_font,
};

/// At the top of the window. Where the picture is does not depend on the texts below it, nor on whether there is one.
const PICTURE_AREA: Vec2 = Vec2::new(WINDOW_SIZE.x, 450.0);
const TEXT_AREA: Vec2 = Vec2::new(560.0, 180.0);
const TEXT_TOP: f32 = WINDOW_SIZE.y / 2.0 - PICTURE_AREA.y - 24.0;
/// From the bottom left corner, where a scene leaves room.
const HINT_MARGIN: f32 = 20.0;

/// Loads the chart with an index from a file. If its song has a cover, passes that to the function as early as possible.
pub type LoadChart = fn(&Path, usize, &dyn Fn(Cover)) -> anyhow::Result<Chart>;

enum DecodedCover {
    Picture(Image),
    Scene(Arc<Animation>, ImageSource),
}

/// A song that is being loaded.
pub struct Loading {
    info: ChartInfo,
    /// From when it has been read until it is on the screen.
    cover: Mutex<Option<DecodedCover>>,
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
            cover: Mutex::default(),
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
            let show = |cover| {
                let cover = match cover {
                    Cover::Picture(data) => match ryg_animation::decode_image(&data) {
                        Ok(image) => DecodedCover::Picture(Image::from_dynamic(image, true, RenderAssetUsages::RENDER_WORLD)),
                        Err(error) => {
                            warn!("the picture of the song is left out: {error}");
                            return;
                        }
                    },
                    Cover::Scene(scene) => {
                        let scene = Arc::new(scene);
                        DecodedCover::Scene(scene.clone(), ImageSource::prepared(Decoder::new(scene), 0.0))
                    }
                };
                *loading.cover.lock().expect("nothing panics with it") = Some(cover);
            };
            let load = || Ok(Game::new(load(&file, index, &show)?, &options)?);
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
        .add_systems(Update, (show_cover, advance_scene).run_if(in_state(Screen::Loading)));
}

/// The texts about the song.
#[derive(Component)]
struct Description;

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
            Description,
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
        Text2d::new("LOADING...\nESC TO LEAVE"),
        Anchor::BOTTOM_LEFT,
        style(16.0, DETAIL_COLOR),
        Transform::from_translation((Vec2::splat(HINT_MARGIN) - WINDOW_SIZE / 2.0).extend(0.0)),
    ));
}

/// Shows the cover once it is there. A scene takes the place of the description.
fn show_cover(
    mut commands: Commands,
    song: Res<LoadingSong>,
    descriptions: Query<Entity, With<Description>>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<AnimationMaterial>>,
) {
    match song.0.cover.lock().expect("nothing panics with it").take() {
        Some(DecodedCover::Picture(image)) => {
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
        Some(DecodedCover::Scene(scene, source)) => {
            for description in descriptions {
                commands.entity(description).despawn();
            }
            commands.spawn((
                DespawnOnExit(Screen::Loading),
                animation::play(scene, source, 0.0, WINDOW_SIZE, &mut images, &mut meshes, &mut materials),
            ));
        }
        None => {}
    }
}

fn advance_scene(time: Res<Time>, scene: Option<Single<&mut Playback>>) {
    if let Some(mut scene) = scene {
        scene.time += time.delta_secs_f64();
    }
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
            cover: Mutex::default(),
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
