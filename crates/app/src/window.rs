//! The game window of a desktop. The main thread does nothing but wait for the events of the window, so that a key is judged
//! the moment it arrives. The game is drawn on a thread of its own, which may wait for the display or fall behind.

use std::{
    mem, panic,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use bevy::{
    app::ScheduleRunnerPlugin,
    platform::cell::SyncCell,
    prelude::*,
    render::pipelined_rendering::PipelinedRenderingPlugin,
    window::{PrimaryWindow, RawHandleWrapper, WindowResized, WindowResolution, WindowWrapper},
};
use ryg_chart::Chart;
use ryg_player::InputKind;
use ryg_session::Session;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, KeyEvent, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, PhysicalKey},
    window::WindowId,
};

#[cfg(target_os = "macos")]
use crate::main_thread::MainThreadTasks;
use crate::{
    Error, Game, Options, WINDOW_SIZE,
    key_bindings::{self, Key},
};

/// Time between frames while the window is hidden. Drawing then may not wait for the display, and would keep a core busy.
const HIDDEN_FRAME_TIME: Duration = Duration::from_millis(16);

/// What other threads ask of the event loop.
pub enum Wake {
    /// To run the tasks which bevy has for the main thread.
    #[cfg(target_os = "macos")]
    Tasks,
    RendererEnded,
}

/// Wakes the event loop on drop, so also when the renderer ends by a panic.
struct RendererEnd(EventLoopProxy<Wake>);

impl Drop for RendererEnd {
    fn drop(&mut self) {
        // Fails when the event loop has ended first, by an error of its own.
        let _ = self.0.send_event(Wake::RendererEnded);
    }
}

/// What the renderer has to know about the window.
enum WindowChange {
    /// Of size 0 while minimized on Windows.
    Resolution(WindowResolution),
    Occluded(bool),
}

struct Renderer {
    window: WindowWrapper<winit::window::Window>,
    /// Closing the channel ends the renderer.
    changes: Option<Sender<WindowChange>>,
    thread: JoinHandle<AppExit>,
}

impl Renderer {
    fn tell(&self, change: WindowChange) {
        if let Some(changes) = &self.changes {
            // Fails when the renderer has just ended.
            let _ = changes.send(change);
        }
    }
}

/// The renderer's end of `Renderer::changes`.
#[derive(Resource)]
struct WindowChanges(SyncCell<Receiver<WindowChange>>);

struct EventHandler {
    /// Taken when the window opens.
    game: Option<Game>,
    session: Arc<Mutex<Session>>,
    keys: &'static [Key],
    proxy: EventLoopProxy<Wake>,
    #[cfg(target_os = "macos")]
    tasks: MainThreadTasks,
    renderer: Option<Result<Renderer, Error>>,
}

/// Plays `chart` in a window until the user leaves.
pub fn run(chart: Chart, options: Options) -> Result<AppExit, Error> {
    let game = Game::new(chart, options)?;
    let event_loop = EventLoop::with_user_event().build()?;
    let mut handler = EventHandler {
        session: game.session.clone(),
        keys: game.song.keys,
        game: Some(game),
        proxy: event_loop.create_proxy(),
        #[cfg(target_os = "macos")]
        tasks: MainThreadTasks::new(event_loop.create_proxy()),
        renderer: None,
    };
    event_loop.run_app(&mut handler)?;

    let renderer = handler
        .renderer
        .expect("the event loop runs until the window has failed or the renderer has ended")?;
    // The window has to outlive what is drawn into it.
    let exit = renderer.thread.join();
    drop(renderer.window);

    exit.or_else(|panic| panic::resume_unwind(panic))
}

impl ApplicationHandler<Wake> for EventHandler {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let Some(game) = self.game.take() else {
            return;
        };
        let renderer = self.open(event_loop, game);
        if renderer.is_err() {
            event_loop.exit();
        }
        self.renderer = Some(renderer);
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let now = Instant::now();
        let Some(Ok(renderer)) = &mut self.renderer else {
            return;
        };
        match event {
            // Synthetic events tell about keys that were already down when the window got the focus.
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state,
                        repeat: false,
                        ..
                    },
                is_synthetic: false,
                ..
            } => {
                if code == KeyCode::Escape {
                    renderer.changes = None;
                    return;
                }
                let kind = match state {
                    ElementState::Pressed => InputKind::Press,
                    ElementState::Released => InputKind::Release,
                };
                let mut session = self.session.lock().expect("a panic ends the game");
                key_bindings::handle_key(&mut session, self.keys, &code, kind, now);
            }
            // The window is not told about keys released while it has no focus.
            WindowEvent::Focused(false) => self.session.lock().expect("a panic ends the game").release_all(now),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                renderer.tell(WindowChange::Resolution(resolution(&renderer.window)));
            }
            WindowEvent::Occluded(is_occluded) => renderer.tell(WindowChange::Occluded(is_occluded)),
            WindowEvent::CloseRequested => renderer.changes = None,
            _ => {}
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        match wake {
            #[cfg(target_os = "macos")]
            Wake::Tasks => self.tasks.run(),
            Wake::RendererEnded => event_loop.exit(),
        }
    }
}

impl EventHandler {
    fn open(&self, event_loop: &ActiveEventLoop, game: Game) -> Result<Renderer, Error> {
        let attributes = winit::window::Window::default_attributes()
            .with_title(game.song.chart.to_string())
            .with_inner_size(LogicalSize::new(WINDOW_SIZE.x, WINDOW_SIZE.y));
        let window = WindowWrapper::new(event_loop.create_window(attributes)?);
        // Taken here, as some systems give it out on the main thread only.
        #[cfg_attr(not(target_os = "linux"), expect(unused_mut))]
        let mut handle = RawHandleWrapper::new(&window)?;
        #[cfg(target_os = "linux")]
        give_own_x_connection(&mut handle);

        let (sender, changes) = mpsc::channel();
        let resolution = resolution(&window);
        let end = RendererEnd(self.proxy.clone());
        #[cfg(target_os = "macos")]
        let executor = self.tasks.executor();
        let thread = thread::Builder::new()
            .name("renderer".into())
            .spawn(move || {
                // Moved in, to be dropped after everything else of this thread.
                let _end = end;
                let plugins = DefaultPlugins
                    .set(WindowPlugin {
                        primary_window: None,
                        ..default()
                    })
                    .disable::<PipelinedRenderingPlugin>()
                    .add(ScheduleRunnerPlugin::run_loop(Duration::ZERO));
                let mut app = game.app(plugins);
                app.insert_resource(WindowChanges(SyncCell::new(changes)))
                    .add_systems(First, follow_window);
                app.world_mut().spawn((Window { resolution, ..default() }, PrimaryWindow, handle));
                #[cfg(target_os = "macos")]
                app.sub_app_mut(bevy::render::RenderApp).insert_resource(executor);
                app.run()
            })
            .map_err(Error::Renderer)?;

        Ok(Renderer {
            window,
            changes: Some(sender),
            thread,
        })
    }
}

fn resolution(window: &winit::window::Window) -> WindowResolution {
    let size = window.inner_size();
    let mut resolution = WindowResolution::new(size.width, size.height);
    resolution.set_scale_factor(window.scale_factor() as f32);

    resolution
}

/// Passes changes of the window on to bevy, slows down while it is hidden, and ends the game when the channel is closed.
fn follow_window(
    mut changes: ResMut<WindowChanges>,
    mut is_occluded: Local<bool>,
    window: Single<(Entity, &mut Window)>,
    mut resized: MessageWriter<WindowResized>,
    mut exit: MessageWriter<AppExit>,
) {
    let (entity, mut window) = window.into_inner();
    let is_hidden = *is_occluded || window.physical_width() == 0;
    let mut wait = if is_hidden { HIDDEN_FRAME_TIME } else { Duration::ZERO };
    loop {
        match changes.0.get().recv_timeout(mem::take(&mut wait)) {
            Ok(WindowChange::Occluded(value)) => *is_occluded = value,
            Ok(WindowChange::Resolution(resolution)) => {
                window.resolution = resolution;
                resized.write(WindowResized {
                    window: entity,
                    width: window.width(),
                    height: window.height(),
                });
            }
            Err(RecvTimeoutError::Timeout) => return,
            Err(RecvTimeoutError::Disconnected) => {
                exit.write(AppExit::Success);
                return;
            }
        }
    }
}

/// winit sleeps until its X connection has something to read. A graphics driver that reads the same connection on another
/// thread may take key events off it into the queue of Xlib without waking winit, which delays them by up to some frames. So
/// the renderer gets a connection of its own.
#[cfg(target_os = "linux")]
fn give_own_x_connection(handle: &mut RawHandleWrapper) {
    use std::ptr::{self, NonNull};

    use winit::raw_window_handle::{RawDisplayHandle, XlibDisplayHandle};

    let RawDisplayHandle::Xlib(shared) = handle.get_display_handle() else {
        return;
    };
    let xlib = x11_dl::xlib::Xlib::open().expect("winit has loaded it");
    // SAFETY: a null name stands for $DISPLAY, the server winit is connected to. winit has made Xlib thread-safe.
    let display = unsafe { (xlib.XOpenDisplay)(ptr::null()) };
    let display = NonNull::new(display).expect("the X server accepts a second connection");
    // SAFETY: the connection is never closed, so the handle stays valid. The window belongs to the same server, where its id is
    // valid on every connection.
    unsafe { handle.set_display_handle(XlibDisplayHandle::new(Some(display.cast()), shared.screen).into()) };
}
