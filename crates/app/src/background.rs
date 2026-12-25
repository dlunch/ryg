//! The animation that comes with a song, beside the lanes.

use bevy::prelude::*;

use crate::{
    Screen, Snapshot, Song, WINDOW_SIZE,
    animation::{AnimationMaterial, Playback},
    playfield,
};

pub fn spawn(
    mut commands: Commands,
    song: Res<Song>,
    snapshot: Res<Snapshot>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<AnimationMaterial>>,
) {
    let Some(animation) = &song.background else { return };
    let left = playfield::width(&song);
    let area = WINDOW_SIZE - Vec2::new(left, 0.0);

    commands.spawn((
        DespawnOnExit(Screen::Playing),
        animation.play(snapshot.time, area, &mut images, &mut meshes, &mut materials),
        Transform::from_xyz(left / 2.0, 0.0, 0.0),
    ));
}

pub fn play(snapshot: Res<Snapshot>, playback: Option<Single<&mut Playback>>) {
    if let Some(mut playback) = playback {
        playback.time = snapshot.time;
    }
}
