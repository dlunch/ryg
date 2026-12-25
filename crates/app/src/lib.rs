//! The game window: feeds the keyboard to the session and draws what the session tells about the song.

mod key_bindings;
mod playfield;
mod result_screen;

use std::sync::{Arc, Mutex};

use bevy::{
    camera::ScalingMode,
    input::{
        ButtonState,
        keyboard::{KeyboardFocusLost, KeyboardInput},
    },
    log::LogPlugin,
    prelude::*,
    window::{PresentMode, WindowResolution},
};
use ryg_chart::Chart;
use ryg_player::InputKind;
use ryg_session::{Frame, Session};
use web_time::Instant;

use crate::key_bindings::LaneKey;

const WINDOW_SIZE: Vec2 = Vec2::new(600.0, 720.0);

pub struct Options {
    pub autoplay: bool,
    /// Scroll speed multiplier.
    pub speed: f32,
    /// Master volume, 0.0 to 1.0.
    pub volume: f32,
    /// SoundFont (.sf2) file contents, needed by charts with MIDI notes.
    pub soundfont: Option<Vec<u8>>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("charts with {0} lanes have no key bindings")]
    UnsupportedLaneCount(u8),
    #[error(transparent)]
    Audio(#[from] ryg_audio::Error),
}

#[derive(States, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Screen {
    #[default]
    Playing,
    Result,
}

/// What stays the same throughout a song.
#[derive(Resource)]
struct Song {
    chart: Arc<Chart>,
    keys: &'static [LaneKey],
    is_autoplay: bool,
}

/// The song as of the current frame. The session itself is out of reach for everything that draws.
#[derive(Resource, Deref)]
struct Snapshot(Frame);

/// Sends the log of this process to the terminal or the browser console. To be called once, however many games are played.
pub fn init_logging() {
    App::new().add_plugins(LogPlugin::default());
}

/// The game that plays `chart` in a window until the user leaves. In a browser its `run` returns at once, and the window is a
/// canvas that fills the page.
pub fn app(chart: Chart, options: Options) -> Result<App, Error> {
    let keys = key_bindings::for_lane_count(chart.lane_count).ok_or(Error::UnsupportedLaneCount(chart.lane_count))?;
    let window = Window {
        title: chart.to_string(),
        resolution: WindowResolution::new(WINDOW_SIZE.x as u32, WINDOW_SIZE.y as u32),
        // Keys are delivered once per frame, so their timing is only as fine as the frame rate.
        present_mode: PresentMode::Mailbox,
        fit_canvas_to_parent: true,
        ..default()
    };

    let mut session = Session::new(chart, options.soundfont.as_deref(), options.volume, options.autoplay)?;
    let song = Song {
        chart: session.chart().clone(),
        keys,
        is_autoplay: options.autoplay,
    };
    let snapshot = Snapshot(session.frame(Instant::now()));
    let session = Arc::new(Mutex::new(session));

    // Creates the event loop, of which a browser page can have another only after the previous one has run. Everything that
    // can fail is done by now.
    let mut app = App::new();
    app.add_plugins(DefaultPlugins.build().disable::<LogPlugin>().set(WindowPlugin {
        primary_window: Some(window),
        ..default()
    }))
    .insert_resource(song)
    .insert_resource(snapshot)
    .insert_resource(playfield::Scroll::new(options.speed))
    .insert_resource(ClearColor(Color::srgb(0.03, 0.03, 0.05)))
    .init_state::<Screen>()
    .add_systems(Startup, (spawn_camera, start(session.clone())))
    .add_systems(OnEnter(Screen::Playing), playfield::spawn)
    .add_systems(OnEnter(Screen::Result), result_screen::spawn)
    .add_systems(
        Update,
        (
            exit_on_escape,
            (
                read_keys(session.clone()),
                take_snapshot(session),
                playfield::spawn_notes,
                playfield::spawn_bar_lines,
                playfield::place_notes,
                playfield::place_bar_lines,
                playfield::light_lanes,
                playfield::show_score,
                playfield::show_combo,
                playfield::show_judgment,
                finish,
            )
                .chain()
                .run_if(in_state(Screen::Playing)),
        ),
    );

    Ok(app)
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::AutoMin {
                min_width: WINDOW_SIZE.x,
                min_height: WINDOW_SIZE.y,
            },
            ..OrthographicProjection::default_2d()
        }),
    ));
}

fn start(session: Arc<Mutex<Session>>) -> impl Fn() -> Result {
    move || Ok(session.lock().expect("a panic ends the game").start()?)
}

fn read_keys(session: Arc<Mutex<Session>>) -> impl FnMut(Res<Song>, MessageReader<KeyboardInput>, MessageReader<KeyboardFocusLost>) {
    move |song, mut key_events, mut focus_losses| {
        let mut session = session.lock().expect("a panic ends the game");
        let now = Instant::now();
        for event in key_events.read().filter(|event| !event.repeat) {
            let Some(lane) = song.keys.iter().position(|(key, _)| *key == event.key_code) else {
                continue;
            };
            let kind = match event.state {
                ButtonState::Pressed => InputKind::Press,
                ButtonState::Released => InputKind::Release,
            };
            session.input(lane as u8, kind, now);
        }
        // The window is not told about keys released while it has no focus.
        if focus_losses.read().count() > 0 {
            session.release_all(now);
        }
    }
}

fn take_snapshot(session: Arc<Mutex<Session>>) -> impl FnMut(ResMut<Snapshot>) {
    move |mut snapshot| snapshot.0 = session.lock().expect("a panic ends the game").frame(Instant::now())
}

fn finish(snapshot: Res<Snapshot>, mut screen: ResMut<NextState<Screen>>) {
    if snapshot.is_finished {
        screen.set(Screen::Result);
    }
}

fn exit_on_escape(keys: Res<ButtonInput<KeyCode>>, mut exit: MessageWriter<AppExit>) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
}
