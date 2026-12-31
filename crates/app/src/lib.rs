//! The game window. The keyboard goes to the session on one path, and what the session tells about the song is drawn on another.

mod animation;
mod background;
#[cfg(target_os = "macos")]
mod busy_gpu;
mod image_source;
mod key_bindings;
#[cfg(target_arch = "wasm32")]
mod keyboard;
mod lane_effects;
#[cfg(not(target_arch = "wasm32"))]
mod loading;
#[cfg(target_os = "macos")]
mod main_thread;
mod pause_menu;
mod playfield;
mod result_screen;
mod search;
#[cfg(not(target_arch = "wasm32"))]
mod song_list;
mod songs;
#[cfg(not(target_arch = "wasm32"))]
mod window;

use std::sync::{Arc, Mutex};

#[cfg(not(target_arch = "wasm32"))]
use bevy::text::{FontSource, GenericFontFamily};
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

#[cfg(not(target_arch = "wasm32"))]
use crate::loading::{Loading, LoadingSong};
pub use crate::songs::ListedChart;
use crate::{key_bindings::Key, pause_menu::Choice};
#[cfg(target_arch = "wasm32")]
pub use crate::{
    key_bindings::for_list,
    songs::{Column, ListInput, Order, Songs},
};
#[cfg(not(target_arch = "wasm32"))]
pub use crate::{
    loading::LoadChart,
    song_list::Library,
    window::{run, run_list},
};

const WINDOW_SIZE: Vec2 = Vec2::new(1280.0, 720.0);
const BACKGROUND: Color = Color::srgb(0.03, 0.03, 0.05);
/// Of texts that matter less than the ones next to them.
#[cfg(not(target_arch = "wasm32"))]
const DETAIL_COLOR: Color = Color::srgb(0.6, 0.6, 0.65);

#[derive(Clone)]
pub struct Options {
    pub autoplay: bool,
    pub settings: Settings,
    /// Contents of a SoundFont (.sf2) file to use instead of the built-in one.
    pub soundfont: Option<Arc<[u8]>>,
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
    /// While there is no song to play.
    #[default]
    List,
    #[cfg(not(target_arch = "wasm32"))]
    Loading,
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
pub struct Snapshot {
    #[deref]
    frame: Frame,
    /// Of the menu of a paused song.
    choice: Choice,
}

/// Sends the log of this process to the terminal or the browser console. To be called once, however many games are played.
pub fn init_logging() {
    App::new().add_plugins(LogPlugin::default());
}

/// A song to be played with the keyboard. What draws it only sees the `Snapshot`.
pub struct Game {
    session: Session,
    keys: &'static [Key],
    /// Where the menu of a paused song stands.
    choice: Choice,
}

/// What the player does.
#[derive(Default)]
enum Act {
    #[default]
    Choosing,
    /// Waits for the song.
    #[cfg(not(target_arch = "wasm32"))]
    Loading(Arc<Loading>),
    /// Is to be told that the song could not be loaded.
    #[cfg(not(target_arch = "wasm32"))]
    Failed(anyhow::Error),
    Playing(Box<Game>),
}

type Stage = Arc<Mutex<Act>>;

impl Game {
    /// Prepares `chart`, which takes long because its sounds are decoded.
    pub fn new(chart: Chart, options: &Options) -> Result<Self, Error> {
        let keys = key_bindings::for_lane_count(chart.lane_count).ok_or(Error::UnsupportedLaneCount(chart.lane_count))?;
        let session = Session::new(chart, options.soundfont.as_deref(), options.settings, options.autoplay)?;

        Ok(Self {
            session,
            keys,
            choice: Choice::Resume,
        })
    }
}

/// What draws the songs on the `stage`, on top of `plugins`, which provide the window.
fn draw(stage: Stage, plugins: PluginGroupBuilder) -> App {
    let mut app = App::new();
    app.add_plugins(plugins.disable::<LogPlugin>())
        .insert_resource(ClearColor(BACKGROUND))
        .init_state::<Screen>()
        .add_systems(Startup, spawn_camera)
        .add_systems(
            OnEnter(Screen::Playing),
            (playfield::spawn, lane_effects::spawn, background::spawn, pause_menu::spawn),
        )
        .add_systems(OnEnter(Screen::Result), result_screen::spawn)
        .add_systems(PreUpdate, follow_stage(stage))
        .add_systems(
            Update,
            (
                background::play,
                playfield::spawn_notes,
                playfield::spawn_bar_lines,
                playfield::place_notes,
                playfield::place_bar_lines,
                lane_effects::show,
                playfield::show_countdown,
                playfield::show_score,
                playfield::show_combo,
                playfield::show_judgment,
                playfield::show_offset,
                playfield::show_settings,
                pause_menu::show,
                finish,
            )
                .chain()
                .run_if(in_state(Screen::Playing)),
        );
    animation::add_to(&mut app);
    // Queueing meshes after sprites may move a text behind its own shadow, https://github.com/bevyengine/bevy/issues/26706.
    // bevy 0.20.2 sets this order itself. The empty system stands between two systems of bevy to order them.
    app.sub_app_mut(RenderApp).add_systems(
        Render,
        (|| {}).in_set(RenderSystems::Queue).after(queue_material2d_meshes).before(queue_sprites),
    );

    app
}

/// What plays `game` on a canvas, which it adds to the page and fills the page with, until the user leaves. Its `run` returns at
/// once, and has to be called, as a page can have another event loop only after the previous one has run.
#[cfg(target_arch = "wasm32")]
pub fn app(game: Game) -> App {
    let window = Window {
        title: game.session.chart().info().to_string(),
        fit_canvas_to_parent: true,
        ..default()
    };
    let stage = Arc::new(Mutex::new(Act::Playing(game.into())));
    let listen = keyboard::listen_to_window(stage.clone());

    let plugins = DefaultPlugins.set(WindowPlugin {
        primary_window: Some(window),
        ..default()
    });
    let mut app = draw(stage.clone(), plugins);
    app.add_observer(listen)
        .add_systems(Startup, start(stage.clone()))
        .add_systems(Update, exit_after_song(stage));

    app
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

/// Starts the song that is there from the beginning.
#[cfg(target_arch = "wasm32")]
fn start(stage: Stage) -> impl Fn() -> Result {
    move || {
        if let Act::Playing(game) = &*stage.lock().expect("a panic ends the game") {
            game.session.start()?;
        }
        Ok(())
    }
}

/// Leaves the canvas when the player has left the song.
#[cfg(target_arch = "wasm32")]
fn exit_after_song(stage: Stage) -> impl Fn(MessageWriter<AppExit>) {
    move |mut exit| {
        if !matches!(*stage.lock().expect("a panic ends the game"), Act::Playing(_)) {
            exit.write(AppExit::Success);
        }
    }
}

/// Font of texts in any language, for which the fonts of the system stand in for each other.
#[cfg(not(target_arch = "wasm32"))]
fn title_font() -> FontSource {
    FontSource::list([FontSource::Generic(GenericFontFamily::SansSerif), FontSource::default()])
}

/// Takes the `Snapshot`, and changes the screen when a song comes, starts over or goes.
fn follow_stage(stage: Stage) -> impl System<In = (), Out = ()> {
    let follow =
        move |mut commands: Commands, snapshot: Option<ResMut<Snapshot>>, screen: Res<State<Screen>>, mut next_screen: ResMut<NextState<Screen>>| {
            let mut stage = stage.lock().expect("a panic ends the game");
            let game = match &mut *stage {
                Act::Playing(game) => game,
                #[cfg(not(target_arch = "wasm32"))]
                Act::Loading(loading) => {
                    if *screen != Screen::Loading {
                        commands.insert_resource(LoadingSong(loading.clone()));
                        next_screen.set(Screen::Loading);
                    }
                    return;
                }
                _ => {
                    if *screen != Screen::List {
                        commands.remove_resource::<Song>();
                        next_screen.set(Screen::List);
                    }
                    return;
                }
            };
            let taken = Snapshot {
                frame: game.session.frame(Instant::now()),
                choice: game.choice,
            };
            match snapshot {
                Some(mut snapshot) if matches!(**screen, Screen::Playing | Screen::Result) => {
                    if taken.restarts != snapshot.restarts {
                        // Enters the screen again, which clears it of what was there before.
                        next_screen.set(Screen::Playing);
                    }
                    *snapshot = taken;
                }
                _ => {
                    commands.insert_resource(Song {
                        chart: game.session.chart().clone(),
                        keys: game.keys,
                        is_autoplay: game.session.is_autoplay(),
                    });
                    commands.insert_resource(taken);
                    next_screen.set(Screen::Playing);
                }
            }
        };

    IntoSystem::into_system(follow)
}

fn finish(snapshot: Res<Snapshot>, mut screen: ResMut<NextState<Screen>>) {
    if snapshot.is_finished {
        screen.set(Screen::Result);
    }
}
