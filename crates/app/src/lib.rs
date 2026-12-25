//! The game window: feeds the keyboard to the player and draws the playfield, both at the time told by the audio output.

mod key_bindings;
mod playfield;
mod result_screen;
mod song;

use bevy::{
    camera::ScalingMode,
    log::LogPlugin,
    prelude::*,
    window::{PresentMode, WindowResolution},
};
use ryg_audio::Audio;
use ryg_chart::Chart;

use crate::song::Song;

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

    let chart = if options.autoplay { song::with_automatic_sounds(chart) } else { chart };
    let audio = Audio::new(&chart, options.soundfont.as_deref(), options.volume)?;

    // Creates the event loop, of which a browser page can have another only after the previous one has run. Everything that
    // can fail is done by now.
    let mut app = App::new();
    app.add_plugins(DefaultPlugins.build().disable::<LogPlugin>().set(WindowPlugin {
        primary_window: Some(window),
        ..default()
    }))
    .insert_resource(Song::new(chart, audio, keys, options.autoplay))
    .insert_resource(playfield::Scroll::new(options.speed))
    .insert_resource(ClearColor(Color::srgb(0.03, 0.03, 0.05)))
    .init_state::<Screen>()
    .add_systems(Startup, (spawn_camera, song::start))
    .add_systems(OnEnter(Screen::Playing), playfield::spawn)
    .add_systems(OnEnter(Screen::Result), result_screen::spawn)
    .add_systems(
        Update,
        (
            exit_on_escape,
            (
                song::play,
                playfield::spawn_notes,
                playfield::spawn_bar_lines,
                playfield::place_notes,
                playfield::place_bar_lines,
                playfield::light_lanes,
                playfield::show_score,
                playfield::show_combo,
                playfield::show_judgment,
                song::finish,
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

fn exit_on_escape(keys: Res<ButtonInput<KeyCode>>, mut exit: MessageWriter<AppExit>) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
}
