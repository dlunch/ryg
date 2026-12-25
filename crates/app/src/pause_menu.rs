//! What a paused song shows on top of it. The keys that choose from it are in `key_bindings`.

use bevy::prelude::*;

use crate::{BACKGROUND, Screen, Snapshot, WINDOW_SIZE};

/// Above everything of the song.
const LAYER: f32 = 10.0;
const DIMMING: f32 = 0.75;

const CHOSEN_COLOR: Color = Color::WHITE;
const COLOR: Color = Color::srgb(0.45, 0.45, 0.50);

#[derive(Component, Clone, Copy, PartialEq)]
pub enum Choice {
    Resume,
    Restart,
    Quit,
}

impl Choice {
    const ALL: [Self; 3] = [Self::Resume, Self::Restart, Self::Quit];

    pub fn previous(self) -> Self {
        Self::ALL[(self as usize).saturating_sub(1)]
    }

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1).min(Self::ALL.len() - 1)]
    }

    fn label(self) -> &'static str {
        match self {
            Self::Resume => "RESUME",
            Self::Restart => "RESTART",
            Self::Quit => "QUIT",
        }
    }
}

#[derive(Component)]
pub struct PauseMenu;

pub fn spawn(mut commands: Commands) {
    commands.spawn((
        DespawnOnExit(Screen::Playing),
        PauseMenu,
        Sprite::from_color(BACKGROUND.with_alpha(DIMMING), WINDOW_SIZE),
        Transform::from_xyz(0.0, 0.0, LAYER),
        Visibility::Hidden,
        children![
            (
                Sprite::from_color(BACKGROUND, Vec2::new(280.0, 300.0)),
                Transform::from_xyz(0.0, 0.0, 1.0)
            ),
            (
                Text2d::new("PAUSED"),
                TextFont::from_font_size(24.0),
                TextColor(COLOR),
                Transform::from_xyz(0.0, 100.0, 2.0),
            ),
            choice(Choice::Resume),
            choice(Choice::Restart),
            choice(Choice::Quit),
        ],
    ));
}

fn choice(choice: Choice) -> impl Bundle {
    (
        choice,
        Text2d::new(choice.label()),
        TextFont::from_font_size(40.0),
        Transform::from_xyz(0.0, 30.0 - 60.0 * choice as u8 as f32, 2.0),
    )
}

pub fn show(snapshot: Res<Snapshot>, menu: Single<&mut Visibility, With<PauseMenu>>, mut choices: Query<(&Choice, &mut TextColor)>) {
    let visibility = if snapshot.is_paused { Visibility::Inherited } else { Visibility::Hidden };
    menu.into_inner().set_if_neq(visibility);
    for (choice, mut color) in &mut choices {
        color.set_if_neq(TextColor(if *choice == snapshot.choice { CHOSEN_COLOR } else { COLOR }));
    }
}
