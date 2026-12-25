use std::{cmp::Ordering, time::Duration};

use bevy::{
    prelude::*,
    sprite::{Anchor, Text2dShadow},
};
use ryg_chart::Beat;
use ryg_player::{Judgment, NoteState};
use ryg_session::{Judged, Settings};

use crate::{Screen, Snapshot, Song, WINDOW_SIZE};

const MARGIN: f32 = 20.0;
/// For the score, however few lanes there are.
const MIN_WIDTH: f32 = 320.0;
/// Room above the lanes for the score.
const HEADER_HEIGHT: f32 = 48.0;
const LANES_TOP: f32 = WINDOW_SIZE.y / 2.0 - HEADER_HEIGHT;
pub const LANES_BOTTOM: f32 = -WINDOW_SIZE.y / 2.0;
/// Where notes are to be hit.
pub const JUDGMENT_LINE: f32 = LANES_BOTTOM + 100.0;
/// Middle of what is above the judgment line.
const LANES_CENTER: f32 = (LANES_TOP + JUDGMENT_LINE) / 2.0;
const MAX_LANE_WIDTH: f32 = 64.0;
pub const LANE_GAP: f32 = 2.0;
const NOTE_HEIGHT: f32 = 14.0;

/// Beats in view above the judgment line at normal speed: one 4/4 measure, as in the arcade games.
const VISIBLE_BEATS: f64 = 4.0;

/// Seconds a judgment stays on the screen.
const JUDGMENT_DURATION: f64 = 0.5;
/// Seconds in which a new judgment shrinks to its size.
const JUDGMENT_POP_DURATION: f64 = 0.1;

/// How long a changed setting stays on the screen.
const SETTING_DURATION: Duration = Duration::from_secs(1);

// Drawing order.
const LANE_LAYER: f32 = 0.0;
pub const LIGHT_LAYER: f32 = 1.0;
const BAR_LINE_LAYER: f32 = 2.0;
const NOTE_LAYER: f32 = 3.0;
const JUDGMENT_LINE_LAYER: f32 = 4.0;
pub const BURST_LAYER: f32 = 5.0;
const TEXT_LAYER: f32 = 6.0;

const LANE_COLORS: [Color; 2] = [Color::srgb(0.09, 0.09, 0.13), Color::srgb(0.12, 0.12, 0.17)];
pub const NOTE_COLORS: [Color; 2] = [Color::srgb(0.25, 0.75, 0.70), Color::srgb(0.95, 0.70, 0.30)];
const FAILED_NOTE_COLOR: Color = Color::srgb(0.30, 0.30, 0.34);

/// Where the beats of the song are on the screen at the moment.
struct Scroll {
    now: Beat,
    height_per_beat: f64,
}

impl Scroll {
    fn new(song: &Song, snapshot: &Snapshot) -> Self {
        Self {
            now: song.chart.timing.beat_at(snapshot.time),
            height_per_beat: f64::from(snapshot.settings.speed) * f64::from(LANES_TOP - JUDGMENT_LINE) / VISIBLE_BEATS,
        }
    }

    fn height(&self, beat: Beat) -> f32 {
        JUDGMENT_LINE + ((beat - self.now).0 * self.height_per_beat) as f32
    }
}

/// Index into `Chart::notes`.
#[derive(Component)]
pub struct FallingNote(pub usize);

#[derive(Component)]
pub struct BarLine(Beat);

#[derive(Component)]
pub struct ScoreText;

#[derive(Component)]
pub struct CountdownText;

#[derive(Component)]
pub struct ComboText;

#[derive(Component)]
pub struct JudgmentText;

/// How early or late the judged key was.
#[derive(Component)]
pub struct OffsetText;

#[derive(Component)]
pub struct SettingText;

/// How many of the chart's notes and bar lines have come into view so far.
#[derive(Resource)]
pub struct Spawned {
    notes: usize,
    bar_lines: usize,
}

/// How much of the window the lanes take, with the score above them.
pub fn width(song: &Song) -> f32 {
    (lane_width(song) * song.keys.len() as f32 + 2.0 * MARGIN).max(MIN_WIDTH)
}

/// Middle of the lanes, which make room for the background.
fn center_x(song: &Song) -> f32 {
    if song.chart.background.is_some() {
        (width(song) - WINDOW_SIZE.x) / 2.0
    } else {
        0.0
    }
}

pub fn lane_width(song: &Song) -> f32 {
    // Leaves a background a square as high as the window.
    let width = if song.chart.background.is_some() {
        WINDOW_SIZE.x - WINDOW_SIZE.y
    } else {
        WINDOW_SIZE.x
    };

    ((width - 2.0 * MARGIN) / song.keys.len() as f32).min(MAX_LANE_WIDTH)
}

/// Centre of a lane.
pub fn lane_x(song: &Song, lane: usize) -> f32 {
    center_x(song) + (lane as f32 - (song.keys.len() - 1) as f32 / 2.0) * lane_width(song)
}

pub fn spawn(mut commands: Commands, song: Res<Song>) {
    commands.insert_resource(Spawned { notes: 0, bar_lines: 0 });
    let center_x = center_x(&song);
    let lane_width = lane_width(&song);
    for (lane, key) in song.keys.iter().enumerate() {
        let x = lane_x(&song, lane);
        commands.spawn((
            DespawnOnExit(Screen::Playing),
            Sprite::from_color(LANE_COLORS[lane % 2], Vec2::new(lane_width - LANE_GAP, LANES_TOP - LANES_BOTTOM)),
            Anchor::BOTTOM_CENTER,
            Transform::from_xyz(x, LANES_BOTTOM, LANE_LAYER),
        ));
        commands.spawn((
            DespawnOnExit(Screen::Playing),
            Text2d::new(key.label),
            TextFont::from_font_size(16.0),
            TextColor(Color::srgb(0.6, 0.6, 0.65)),
            Transform::from_xyz(x, (JUDGMENT_LINE + LANES_BOTTOM) / 2.0, TEXT_LAYER),
        ));
    }
    commands.spawn((
        DespawnOnExit(Screen::Playing),
        Sprite::from_color(Color::srgb(0.9, 0.9, 0.95), Vec2::new(lane_width * song.keys.len() as f32, 3.0)),
        Anchor::TOP_CENTER,
        Transform::from_xyz(center_x, JUDGMENT_LINE, JUDGMENT_LINE_LAYER),
    ));

    let half_width = width(&song) / 2.0;
    let header_y = WINDOW_SIZE.y / 2.0 - HEADER_HEIGHT / 2.0;
    commands.spawn((
        DespawnOnExit(Screen::Playing),
        ScoreText,
        Text2d::default(),
        TextFont::from_font_size(24.0),
        Anchor::CENTER_LEFT,
        Transform::from_xyz(center_x - half_width + MARGIN, header_y, TEXT_LAYER),
    ));
    if song.is_autoplay {
        commands.spawn((
            DespawnOnExit(Screen::Playing),
            Text2d::new("AUTOPLAY"),
            TextFont::from_font_size(16.0),
            TextColor(Color::srgb(0.6, 0.6, 0.65)),
            Anchor::CENTER_RIGHT,
            Transform::from_xyz(center_x + half_width - MARGIN, header_y, TEXT_LAYER),
        ));
    }
    commands.spawn((
        DespawnOnExit(Screen::Playing),
        SettingText,
        Text2d::default(),
        TextFont::from_font_size(20.0),
        Text2dShadow::default(),
        Transform::from_xyz(center_x, LANES_TOP - 20.0, TEXT_LAYER),
    ));
    commands.spawn((
        DespawnOnExit(Screen::Playing),
        CountdownText,
        Text2d::default(),
        TextFont::from_font_size(120.0),
        Transform::from_xyz(center_x, LANES_CENTER, TEXT_LAYER),
    ));
    commands.spawn((
        DespawnOnExit(Screen::Playing),
        ComboText,
        Text2d::default(),
        TextFont::from_font_size(56.0),
        Text2dShadow::default(),
        Transform::from_xyz(center_x, LANES_CENTER, TEXT_LAYER),
    ));
    commands.spawn((
        DespawnOnExit(Screen::Playing),
        JudgmentText,
        Text2d::default(),
        TextFont::from_font_size(32.0),
        Text2dShadow::default(),
        Transform::from_xyz(center_x, LANES_CENTER - 60.0, TEXT_LAYER),
    ));
    commands.spawn((
        DespawnOnExit(Screen::Playing),
        OffsetText,
        Text2d::default(),
        TextFont::from_font_size(20.0),
        Text2dShadow::default(),
        Transform::from_xyz(center_x, LANES_CENTER - 92.0, TEXT_LAYER),
    ));
}

pub fn spawn_notes(mut commands: Commands, song: Res<Song>, snapshot: Res<Snapshot>, mut spawned: ResMut<Spawned>) {
    let scroll = Scroll::new(&song, &snapshot);
    let width = lane_width(&song) - 2.0 * LANE_GAP;
    while let Some(note) = song.chart.notes.get(spawned.notes)
        && scroll.height(note.beat) < LANES_TOP
    {
        let lane = usize::from(note.lane);
        commands.spawn((
            DespawnOnExit(Screen::Playing),
            FallingNote(spawned.notes),
            Sprite::from_color(NOTE_COLORS[lane % 2], Vec2::new(width, NOTE_HEIGHT)),
            Anchor::BOTTOM_CENTER,
            Transform::from_xyz(lane_x(&song, lane), LANES_TOP, NOTE_LAYER),
        ));
        spawned.notes += 1;
    }
}

pub fn spawn_bar_lines(mut commands: Commands, song: Res<Song>, snapshot: Res<Snapshot>, mut spawned: ResMut<Spawned>) {
    let scroll = Scroll::new(&song, &snapshot);
    while let Some(&beat) = song.chart.bar_lines.get(spawned.bar_lines)
        && scroll.height(beat) < LANES_TOP
    {
        commands.spawn((
            DespawnOnExit(Screen::Playing),
            BarLine(beat),
            Sprite::from_color(Color::srgb(0.30, 0.30, 0.36), Vec2::new(lane_width(&song) * song.keys.len() as f32, 1.0)),
            Transform::from_xyz(center_x(&song), LANES_TOP, BAR_LINE_LAYER),
        ));
        spawned.bar_lines += 1;
    }
}

pub fn place_notes(
    mut commands: Commands,
    song: Res<Song>,
    snapshot: Res<Snapshot>,
    mut notes: Query<(Entity, &FallingNote, &mut Transform, &mut Sprite)>,
) {
    let scroll = Scroll::new(&song, &snapshot);
    for (entity, &FallingNote(index), mut transform, mut sprite) in &mut notes {
        let note = &song.chart.notes[index];
        let state = snapshot.note_states[index];
        let mut bottom = scroll.height(note.beat);
        let top = note.hold_end.map_or(bottom, |end| scroll.height(end)).max(bottom + NOTE_HEIGHT);
        if state == NoteState::Cleared || top < LANES_BOTTOM {
            commands.entity(entity).despawn();
            continue;
        }

        match state {
            // What is left of the hold stands on the judgment line.
            NoteState::Held => {
                bottom = bottom.max(JUDGMENT_LINE);
                sprite.color = NOTE_COLORS[usize::from(note.lane) % 2].mix(&Color::WHITE, 0.4);
            }
            NoteState::Failed => sprite.color = FAILED_NOTE_COLOR,
            NoteState::Pending | NoteState::Cleared => {}
        }
        transform.translation.y = bottom;
        sprite.custom_size = sprite.custom_size.map(|size| size.with_y((top.min(LANES_TOP) - bottom).max(0.0)));
    }
}

pub fn place_bar_lines(song: Res<Song>, snapshot: Res<Snapshot>, mut bar_lines: Query<(&BarLine, &mut Transform, &mut Visibility)>) {
    let scroll = Scroll::new(&song, &snapshot);
    for (&BarLine(beat), mut transform, mut visibility) in &mut bar_lines {
        let height = scroll.height(beat);
        transform.translation.y = height;
        // A higher speed moves some back up, and so does resuming the song.
        let is_in_view = (LANES_BOTTOM..LANES_TOP).contains(&height);
        visibility.set_if_neq(if is_in_view { Visibility::Inherited } else { Visibility::Hidden });
    }
}

pub fn show_countdown(snapshot: Res<Snapshot>, text: Single<&mut Text2d, With<CountdownText>>) {
    let mut text = text.into_inner().map_unchanged(|text| &mut text.0);
    text.set_if_neq(snapshot.countdown.map(|count| count.to_string()).unwrap_or_default());
}

pub fn show_score(snapshot: Res<Snapshot>, text: Single<&mut Text2d, With<ScoreText>>) {
    let mut text = text.into_inner().map_unchanged(|text| &mut text.0);
    text.set_if_neq(format!("SCORE {:07}", snapshot.tally.score()));
}

pub fn show_combo(snapshot: Res<Snapshot>, text: Single<&mut Text2d, With<ComboText>>) {
    let mut text = text.into_inner().map_unchanged(|text| &mut text.0);
    let combo = snapshot.tally.combo();
    // A countdown is shown in the same place.
    let is_shown = combo > 0 && snapshot.countdown.is_none();
    text.set_if_neq(if is_shown { combo.to_string() } else { String::new() });
}

pub fn show_judgment(snapshot: Res<Snapshot>, text: Single<(&mut Text2d, &mut TextColor, &mut Transform), With<JudgmentText>>) {
    let (text, mut color, mut transform) = text.into_inner();
    let mut text = text.map_unchanged(|text| &mut text.0);
    let Some(judged) = recent_judgment(&snapshot) else {
        text.set_if_neq(String::new());
        return;
    };
    text.set_if_neq(judgment_name(judged.judgment));
    color.set_if_neq(TextColor(judgment_color(judged.judgment)));
    let pop = 1.0 - ((snapshot.time - judged.time) / JUDGMENT_POP_DURATION).clamp(0.0, 1.0);
    transform.scale = Vec3::splat(1.0 + 0.35 * pop as f32);
}

pub fn show_offset(snapshot: Res<Snapshot>, text: Single<(&mut Text2d, &mut TextColor), With<OffsetText>>) {
    let (text, mut color) = text.into_inner();
    let mut text = text.map_unchanged(|text| &mut text.0);
    let Some(offset) = recent_judgment(&snapshot).and_then(|judged| judged.offset) else {
        text.set_if_neq(String::new());
        return;
    };
    let milliseconds = (offset * 1000.0).round() as i32;
    let (label, label_color) = match milliseconds.cmp(&0) {
        Ordering::Less => (format!("FAST {milliseconds}ms"), Color::srgb(0.50, 0.70, 1.00)),
        Ordering::Equal => ("0ms".into(), Color::WHITE),
        Ordering::Greater => (format!("SLOW +{milliseconds}ms"), Color::srgb(1.00, 0.60, 0.75)),
    };
    text.set_if_neq(label);
    color.set_if_neq(TextColor(label_color));
}

fn recent_judgment(snapshot: &Snapshot) -> Option<Judged> {
    snapshot.judged.filter(|judged| snapshot.time - judged.time < JUDGMENT_DURATION)
}

/// Shows a setting for a while after it has changed.
pub fn show_settings(
    snapshot: Res<Snapshot>,
    time: Res<Time>,
    text: Single<&mut Text2d, With<SettingText>>,
    mut last: Local<Option<Settings>>,
    mut shown_until: Local<Duration>,
) {
    let settings = snapshot.settings;
    let mut text = text.into_inner().map_unchanged(|text| &mut text.0);
    let Some(last) = last.replace(settings) else {
        return;
    };
    if settings.speed != last.speed {
        text.set_if_neq(format!("SPEED {:.2}", settings.speed));
        *shown_until = time.elapsed() + SETTING_DURATION;
    }
    if settings.volume != last.volume {
        text.set_if_neq(format!("VOLUME {:.0}%", settings.volume * 100.0));
        *shown_until = time.elapsed() + SETTING_DURATION;
    }
    if time.elapsed() >= *shown_until {
        text.set_if_neq(String::new());
    }
}

pub fn judgment_name(judgment: Judgment) -> String {
    format!("{judgment:?}").to_uppercase()
}

pub fn judgment_color(judgment: Judgment) -> Color {
    match judgment {
        Judgment::Perfect => Color::srgb(0.55, 0.95, 0.90),
        Judgment::Great => Color::srgb(0.55, 0.90, 0.50),
        Judgment::Good => Color::srgb(0.95, 0.85, 0.45),
        Judgment::Bad => Color::srgb(0.95, 0.55, 0.35),
        Judgment::Miss => Color::srgb(0.90, 0.35, 0.40),
    }
}
