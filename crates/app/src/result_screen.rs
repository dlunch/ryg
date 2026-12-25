use bevy::prelude::*;
use ryg_player::Judgment;

use crate::{Screen, Snapshot, playfield::judgment_name};

pub fn spawn(mut commands: Commands, snapshot: Res<Snapshot>) {
    let tally = &snapshot.tally;
    let mut lines = vec![
        format!("SCORE {:>9}", tally.score()),
        format!("MAX COMBO {:>5}", tally.max_combo()),
        String::new(),
    ];
    lines.extend(Judgment::ALL.map(|judgment| format!("{:<8}{:>7}", judgment_name(judgment), tally.count(judgment))));
    for line in &lines {
        info!("{line}");
    }
    lines.extend([String::new(), "R TO RESTART".into(), "ESC TO LEAVE".into()]);

    commands.spawn((
        DespawnOnExit(Screen::Result),
        Text2d::new(lines.join("\n")),
        TextFont::from_font_size(32.0),
        TextLayout::justify(Justify::Center),
    ));
}
