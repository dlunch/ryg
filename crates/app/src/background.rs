//! The animation that comes with a song, beside the lanes.

use bevy::prelude::*;

use crate::{
    Screen, Snapshot, Song, WINDOW_SIZE,
    animation::{self, AnimationMaterial, Playback},
    image_source::ImageSource,
    playfield,
};

/// Seconds in which the background shows that a note was missed.
const CUTAWAY_DURATION: f64 = 0.5;

pub fn spawn(
    mut commands: Commands,
    song: Res<Song>,
    snapshot: Res<Snapshot>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<AnimationMaterial>>,
) {
    let Some(animation) = &song.chart.background else { return };
    let source = ImageSource::new(animation);
    let left = playfield::width(&song);
    let area = WINDOW_SIZE - Vec2::new(left, 0.0);

    commands.spawn((
        DespawnOnExit(Screen::Playing),
        animation::play(
            animation.clone(),
            source,
            snapshot.background_time,
            area,
            &mut images,
            &mut meshes,
            &mut materials,
        ),
        Transform::from_xyz(left / 2.0, 0.0, 0.0),
    ));
}

pub fn play(snapshot: Res<Snapshot>, playback: Option<Single<&mut Playback>>) {
    if let Some(mut playback) = playback {
        playback.time = snapshot.background_time;
        playback.is_cut_away = snapshot.combo_broken.is_some_and(|time| snapshot.time < time + CUTAWAY_DURATION);
    }
}
