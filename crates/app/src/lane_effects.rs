//! What happens in the lanes when keys go down and notes are judged. All of it follows from the time of the song and the latest
//! judgment of each lane, so nothing has to be remembered from frame to frame.

use std::f64::consts::TAU;

use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    sprite::Anchor,
};
use ryg_player::{Judgment, NoteState};
use ryg_session::Lane;

use crate::{
    Screen, Snapshot, Song,
    playfield::{BURST_LAYER, FallingNote, JUDGMENT_LINE, LANE_GAP, LANES_BOTTOM, LIGHT_LAYER, NOTE_COLORS, judgment_color, lane_width, lane_x},
};

/// Seconds in which the burst of a hit fades, or settles while its key stays down.
const BURST_DURATION: f64 = 0.25;
/// Share of its brightness that a burst settles to.
const SETTLED_STRENGTH: f32 = 0.6;
/// Seconds a miss is shown, longer than a burst as it does not catch the eye by itself.
const MISS_DURATION: f64 = 0.4;

/// How often a second what is held pulses.
const HOLD_PULSES: f64 = 6.0;

/// How the burst of a judgment looks at first. A better one is larger in every way.
struct Burst {
    /// Share of the lane it is wide.
    width: f32,
    thickness: f32,
    /// How far it shines up the lane.
    beam_height: f32,
}

/// `None` for a miss, which gets no burst.
fn burst(judgment: Judgment) -> Option<Burst> {
    let (width, thickness, beam_height) = match judgment {
        Judgment::Perfect => (1.2, 26.0, 220.0),
        Judgment::Great => (1.0, 18.0, 150.0),
        Judgment::Good => (0.8, 11.0, 80.0),
        Judgment::Bad => (0.6, 8.0, 40.0),
        Judgment::Miss => return None,
    };

    Some(Burst {
        width,
        thickness,
        beam_height,
    })
}

#[derive(Component)]
pub struct Effect {
    lane: usize,
    part: Part,
}

#[derive(Clone, Copy)]
enum Part {
    /// Shines up the lane while its key is down without holding a note, unless it has just hit one.
    KeyBeam,
    /// Fills the lane below the judgment line, where the key is, in the colour of the judgment, else of the note that is held, else in white.
    Key,
    /// Shines up the lane when a note is hit, until its key goes up.
    HitBeam,
    /// On the judgment line, for every judgment and while a note is held.
    Line,
}

pub fn spawn(mut commands: Commands, song: Res<Song>, mut images: ResMut<Assets<Image>>) {
    let beam = images.add(beam_image());
    for lane in 0..song.keys.len() {
        // Everything but the burst is behind the notes.
        for (part, image, anchor, y, layer) in [
            (Part::KeyBeam, beam.clone(), Anchor::BOTTOM_CENTER, JUDGMENT_LINE, LIGHT_LAYER),
            (Part::Key, default(), Anchor::BOTTOM_CENTER, LANES_BOTTOM, LIGHT_LAYER),
            (Part::HitBeam, beam.clone(), Anchor::BOTTOM_CENTER, JUDGMENT_LINE, LIGHT_LAYER + 0.5),
            (Part::Line, default(), Anchor::CENTER, JUDGMENT_LINE, BURST_LAYER),
        ] {
            commands.spawn((
                DespawnOnExit(Screen::Playing),
                Effect { lane, part },
                Sprite { image, ..default() },
                anchor,
                Transform::from_xyz(lane_x(&song, lane), y, layer),
                Visibility::Hidden,
            ));
        }
    }
}

/// White, fading out towards the top.
fn beam_image() -> Image {
    let size = Extent3d {
        width: 1,
        height: 64,
        ..default()
    };
    let pixels = (0..size.height).flat_map(|y| [255, 255, 255, (255 * y / (size.height - 1)) as u8]);

    Image::new(
        size,
        TextureDimension::D2,
        pixels.collect(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

pub fn show(song: Res<Song>, snapshot: Res<Snapshot>, notes: Query<&FallingNote>, mut effects: Query<(&Effect, &mut Sprite, &mut Visibility)>) {
    let mut is_held = vec![false; song.keys.len()];
    for &FallingNote(index) in &notes {
        is_held[usize::from(song.chart.notes[index].lane)] |= snapshot.note_states[index] == NoteState::Held;
    }

    let width = lane_width(&song) - LANE_GAP;
    for (&Effect { lane, part }, mut sprite, mut visibility) in &mut effects {
        let held_color = is_held[lane].then(|| NOTE_COLORS[lane % 2].mix(&Color::WHITE, 0.4));
        let Some((size, color)) = look(part, &snapshot.lanes[lane], held_color, snapshot.time) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        sprite.custom_size = Some(size * Vec2::new(width, 1.0));
        sprite.color = color;
        visibility.set_if_neq(Visibility::Inherited);
    }
}

/// The size, with the width as a share of the lane, and the colour of a part at `time`; `None` if there is nothing to see.
/// `held_color` is there while the lane has a note that is held.
fn look(part: Part, lane: &Lane, held_color: Option<Color>, time: f64) -> Option<(Vec2, Color)> {
    let key_size = Vec2::new(1.0, JUDGMENT_LINE - LANES_BOTTOM);
    // While the key that was judged is down. A note that is held has a look of its own after the burst.
    let settles = lane.is_lit && held_color.is_none() && lane.judged.is_some_and(|judged| judged.offset.is_some());
    let judged = lane.judged.and_then(|judged| {
        let duration = if judged.judgment == Judgment::Miss {
            MISS_DURATION
        } else {
            BURST_DURATION
        };
        // From 0 to 1.
        let progress = ((time - judged.time) / duration).clamp(0.0, 1.0) as f32;

        (progress < 1.0 || settles).then_some((judged.judgment, progress))
    });
    let Some((judgment, progress)) = judged else {
        if let Some(color) = held_color {
            let pulse = (time * HOLD_PULSES * TAU).sin() as f32;
            return match part {
                Part::KeyBeam | Part::HitBeam => None,
                Part::Key => Some((key_size, color.with_alpha(0.35 + 0.15 * pulse))),
                Part::Line => Some((Vec2::new(1.2, 15.0 + 5.0 * pulse), color.mix(&Color::WHITE, 0.6))),
            };
        }
        return match part {
            Part::KeyBeam => lane.is_lit.then_some((Vec2::new(1.0, 200.0), Color::srgba(1.0, 1.0, 1.0, 0.10))),
            Part::Key => lane.is_lit.then_some((key_size, Color::srgba(1.0, 1.0, 1.0, 0.10))),
            Part::HitBeam | Part::Line => None,
        };
    };

    let color = judgment_color(judgment);
    let faded = if settles { 1.0 - SETTLED_STRENGTH } else { 1.0 };
    let strength = 1.0 - faded * progress * progress;
    match (part, burst(judgment)) {
        (Part::KeyBeam, _) => None,
        (Part::Key, _) => Some((key_size, color.with_alpha(0.3 * strength))),
        (Part::HitBeam, burst) => burst.map(|burst| (Vec2::new(1.0, burst.beam_height), color.with_alpha(0.3 * strength))),
        (Part::Line, Some(burst)) => {
            let core = if judgment == Judgment::Perfect { 0.7 * strength } else { 0.0 };
            Some((
                Vec2::new(burst.width, burst.thickness * (1.0 + 0.9 * progress * (1.0 - progress))),
                color.mix(&Color::WHITE, core).with_alpha(strength),
            ))
        }
        (Part::Line, None) => Some((Vec2::new(1.0, 8.0), color.with_alpha(strength))),
    }
}
