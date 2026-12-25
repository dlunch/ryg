use bevy::prelude::*;
use ryg_player::Judgment;

use crate::{Screen, playfield::judgment_name, song::Song};

pub fn spawn(mut commands: Commands, song: Res<Song>) {
    let player = &song.player;
    let mut lines = vec![
        format!("SCORE {:>9}", player.score()),
        format!("MAX COMBO {:>5}", player.max_combo()),
        String::new(),
    ];
    lines.extend(Judgment::ALL.map(|judgment| format!("{:<8}{:>7}", judgment_name(judgment), player.count(judgment))));
    for line in &lines {
        info!("{line}");
    }
    lines.extend([String::new(), "ESC TO QUIT".into()]);

    commands.spawn((
        DespawnOnExit(Screen::Result),
        Text2d::new(lines.join("\n")),
        TextFont::from_font_size(32.0),
        TextLayout::justify(Justify::Center),
    ));
}
