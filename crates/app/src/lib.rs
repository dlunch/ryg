//! The game window. The keyboard goes to the session on one path, and what the session tells about the song is drawn on another.

mod key_bindings;
#[cfg(target_arch = "wasm32")]
mod keyboard;
#[cfg(target_os = "macos")]
mod main_thread;
mod playfield;
mod result_screen;
#[cfg(not(target_arch = "wasm32"))]
mod window;

use std::sync::{Arc, Mutex};

use bevy::{
    app::PluginGroupBuilder,
    camera::ScalingMode,
    log::LogPlugin,
    prelude::*,
    render::{Render, RenderApp, RenderSystems},
    sprite_render::{queue_material2d_meshes, queue_sprites},
};
use ryg_chart::Chart;
use ryg_session::{Frame, Session};
pub use ryg_session::{SPEEDS, Settings};
use web_time::Instant;

use crate::key_bindings::Key;
#[cfg(not(target_arch = "wasm32"))]
pub use crate::window::run;

const WINDOW_SIZE: Vec2 = Vec2::new(600.0, 720.0);

pub struct Options {
    pub autoplay: bool,
    pub settings: Settings,
    /// Contents of a SoundFont (.sf2) file to use instead of the built-in one.
    pub soundfont: Option<Vec<u8>>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("charts with {0} lanes have no key bindings")]
    UnsupportedLaneCount(u8),
    #[error(transparent)]
    Audio(#[from] ryg_audio::Error),
    #[cfg(not(target_arch = "wasm32"))]
    #[error("no connection to the display: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),
    #[cfg(not(target_arch = "wasm32"))]
    #[error("cannot open a window: {0}")]
    Window(#[from] winit::error::OsError),
    #[cfg(not(target_arch = "wasm32"))]
    #[error("cannot draw into the window: {0}")]
    WindowHandle(#[from] winit::raw_window_handle::HandleError),
    #[cfg(not(target_arch = "wasm32"))]
    #[error("cannot start the thread that draws: {0}")]
    Renderer(#[source] std::io::Error),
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
    keys: &'static [Key],
    is_autoplay: bool,
}

/// The song as of the current frame. The session itself is out of reach for everything that draws.
#[derive(Resource, Deref)]
pub struct Snapshot(Frame);

/// Sends the log of this process to the terminal or the browser console. To be called once, however many games are played.
pub fn init_logging() {
    App::new().add_plugins(LogPlugin::default());
}

/// A song that is ready to be played.
struct Game {
    /// For the keyboard. What draws the game only sees the `Snapshot`.
    session: Arc<Mutex<Session>>,
    song: Song,
}

impl Game {
    fn new(chart: Chart, options: Options) -> Result<Self, Error> {
        let keys = key_bindings::for_lane_count(chart.lane_count).ok_or(Error::UnsupportedLaneCount(chart.lane_count))?;
        let session = Session::new(chart, options.soundfont.as_deref(), options.settings, options.autoplay)?;

        Ok(Self {
            song: Song {
                chart: session.chart().clone(),
                keys,
                is_autoplay: options.autoplay,
            },
            session: Arc::new(Mutex::new(session)),
        })
    }

    /// What draws the song, on top of `plugins`, which provide the window.
    fn app(self, plugins: PluginGroupBuilder) -> App {
        let snapshot = Snapshot(self.session.lock().expect("a panic ends the game").frame(Instant::now()));

        let mut app = App::new();
        app.add_plugins(plugins.disable::<LogPlugin>())
            .insert_resource(self.song)
            .insert_resource(snapshot)
            .insert_resource(ClearColor(Color::srgb(0.03, 0.03, 0.05)))
            .init_state::<Screen>()
            .add_systems(Startup, (spawn_camera, start(self.session.clone())))
            .add_systems(OnEnter(Screen::Playing), playfield::spawn)
            .add_systems(OnEnter(Screen::Result), result_screen::spawn)
            .add_systems(PreUpdate, (take_snapshot(self.session), follow_restarts).chain())
            .add_systems(
                Update,
                (
                    playfield::spawn_notes,
                    playfield::spawn_bar_lines,
                    playfield::place_notes,
                    playfield::place_bar_lines,
                    playfield::light_lanes,
                    playfield::show_countdown,
                    playfield::show_score,
                    playfield::show_combo,
                    playfield::show_judgment,
                    playfield::show_offset,
                    playfield::show_settings,
                    finish,
                )
                    .chain()
                    .run_if(in_state(Screen::Playing)),
            );
        // Queueing meshes after sprites may move a text behind its own shadow, https://github.com/bevyengine/bevy/issues/26706.
        // bevy 0.20.2 sets this order itself. The empty system stands between two systems of bevy to order them.
        app.sub_app_mut(RenderApp).add_systems(
            Render,
            (|| {}).in_set(RenderSystems::Queue).after(queue_material2d_meshes).before(queue_sprites),
        );

        app
    }
}

/// The game that plays `chart` on a canvas, which it adds to the page and fills the page with, until the user leaves. Its `run`
/// returns at once.
#[cfg(target_arch = "wasm32")]
pub fn app(chart: Chart, options: Options) -> Result<App, Error> {
    let game = Game::new(chart, options)?;
    let window = Window {
        title: game.song.chart.to_string(),
        fit_canvas_to_parent: true,
        ..default()
    };
    let listen = keyboard::listen_to_window(game.session.clone(), game.song.keys);

    // Creates the event loop, of which a page can have another only after the previous one has run. Everything that can fail
    // is done by now.
    let mut app = game.app(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(window),
        ..default()
    }));
    app.add_observer(listen).add_systems(Update, keyboard::exit_on_escape);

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

fn take_snapshot(session: Arc<Mutex<Session>>) -> impl FnMut(ResMut<Snapshot>) {
    move |mut snapshot| snapshot.0 = session.lock().expect("a panic ends the game").frame(Instant::now())
}

/// Enters the screen of the song again, which clears it of what was there before the restart.
fn follow_restarts(snapshot: Res<Snapshot>, mut restarts: Local<u32>, mut screen: ResMut<NextState<Screen>>) {
    if snapshot.restarts != *restarts {
        *restarts = snapshot.restarts;
        screen.set(Screen::Playing);
    }
}

fn finish(snapshot: Res<Snapshot>, mut screen: ResMut<NextState<Screen>>) {
    if snapshot.is_finished {
        screen.set(Screen::Result);
    }
}
