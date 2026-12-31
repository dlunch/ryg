//! The game window of a desktop. The main thread does nothing but wait for the events of the window, so that a key is judged
//! the moment it arrives. The game is drawn on a thread of its own, which may wait for the display or fall behind.

use std::{
    mem, panic,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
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
use ryg_player::InputKind;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{ElementState, Ime, KeyEvent, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, PhysicalKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
    window::WindowId,
};

#[cfg(target_os = "macos")]
use crate::main_thread::MainThreadTasks;
use crate::{
    Act, Error, ListedChart, Options, Screen, Stage, WINDOW_SIZE, key_bindings,
    loading::{self, LoadChart, Loader},
    song_list::{self, HEADER_HEIGHT, Library, ListEvent},
};

/// Time between frames while the window is hidden. Drawing then may not wait for the display, and would keep a core busy.
const HIDDEN_FRAME_TIME: Duration = Duration::from_millis(16);

/// What other threads ask of the event loop.
pub enum Wake {
    /// To run the tasks which bevy has for the main thread.
    #[cfg(target_os = "macos")]
    Tasks,
    RendererEnded,
    /// To let input methods take the keys, which they would delay during a song, or not anymore.
    ComposeText(bool),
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
    ListEvent(ListEvent),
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

/// Adds what chooses the songs to play.
type AddChoice = Box<dyn FnOnce(&mut App) + Send>;

struct EventHandler {
    title: String,
    stage: Stage,
    /// Whether the player gets to a song list by leaving a song.
    has_list: bool,
    /// Taken when the window opens.
    add_choice: Option<AddChoice>,
    proxy: EventLoopProxy<Wake>,
    #[cfg(target_os = "macos")]
    tasks: MainThreadTasks,
    renderer: Option<Result<Renderer, Error>>,
}

/// Plays `chart`, which `load` loads, in a window until the user leaves.
pub fn run(chart: ListedChart, load: LoadChart, options: Options) -> anyhow::Result<AppExit> {
    let stage = Stage::default();
    let title = chart.info.to_string();
    let settings = options.settings;
    let loader = Loader {
        load,
        options,
        stage: stage.clone(),
    };
    let fail = exit_on_failure(stage.clone());
    let add_choice = move |app: &mut App| {
        // Not before the window is there, for the player to see the song from its start on.
        app.add_systems(Startup, move || loader.play(&chart, settings)).add_systems(Update, fail);
    };
    let exit = open_window(title, stage.clone(), false, Box::new(add_choice))?;

    match mem::take(&mut *stage.lock().expect("a panic ends the game")) {
        Act::Failed(error) => Err(error),
        _ => Ok(exit),
    }
}

fn exit_on_failure(stage: Stage) -> impl Fn(MessageWriter<AppExit>) {
    move |mut exit| {
        if matches!(*stage.lock().expect("a panic ends the game"), Act::Failed(_)) {
            exit.write(AppExit::error());
        }
    }
}

/// Lets the user play the charts of `library` in a window, one after another, until they leave the list.
pub fn run_list(library: Library, options: Options) -> Result<AppExit, Error> {
    let stage = Stage::default();
    let loader = Loader {
        load: library.load,
        options,
        stage: stage.clone(),
    };

    open_window("ryg".into(), stage, true, Box::new(|app| song_list::add_to(app, library.charts, loader)))
}

fn open_window(title: String, stage: Stage, has_list: bool, add_choice: AddChoice) -> Result<AppExit, Error> {
    let event_loop = EventLoop::with_user_event().build()?;
    let mut handler = EventHandler {
        title,
        stage,
        has_list,
        add_choice: Some(add_choice),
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
        if self.renderer.is_some() {
            return;
        }
        let renderer = self.open(event_loop);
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
                    ref event @ KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state,
                        repeat,
                        ..
                    },
                is_synthetic: false,
                ..
            } => {
                let mut stage = self.stage.lock().expect("a panic ends the game");
                let is_left = match &mut *stage {
                    Act::Playing(_) if repeat => false,
                    Act::Playing(game) => {
                        let kind = match state {
                            ElementState::Pressed => InputKind::Press,
                            ElementState::Released => InputKind::Release,
                        };
                        key_bindings::handle_key(game, &code, kind, now)
                    }
                    Act::Choosing if self.has_list => {
                        if state == ElementState::Pressed
                            && let Some(event) = list_event(event, code)
                        {
                            renderer.tell(WindowChange::ListEvent(event));
                        }
                        false
                    }
                    Act::Choosing | Act::Loading(_) | Act::Failed(_) => code == KeyCode::Escape && state == ElementState::Pressed && !repeat,
                };
                if !is_left {
                    return;
                }
                let act = mem::take(&mut *stage);
                // The sound ends outside of the lock.
                drop(stage);
                drop(act);
                if !self.has_list {
                    renderer.changes = None;
                }
            }
            WindowEvent::Ime(ime) if matches!(*self.stage.lock().expect("a panic ends the game"), Act::Choosing) => match ime {
                Ime::Preedit(text, _) => renderer.tell(WindowChange::ListEvent(ListEvent::Composition(text))),
                Ime::Commit(text) => renderer.tell(WindowChange::ListEvent(ListEvent::Text(text))),
                Ime::Enabled | Ime::Disabled => {}
            },
            // The window is not told about keys released while it has no focus.
            WindowEvent::Focused(false) => {
                if let Act::Playing(game) = &mut *self.stage.lock().expect("a panic ends the game") {
                    game.session.release_all(now);
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                renderer.tell(WindowChange::Resolution(resolution(&renderer.window)));
                place_input_method(&renderer.window);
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
            Wake::ComposeText(is_allowed) => {
                if let Some(Ok(renderer)) = &self.renderer {
                    renderer.window.set_ime_allowed(is_allowed);
                    place_input_method(&renderer.window);
                }
            }
        }
    }
}

impl EventHandler {
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<Renderer, Error> {
        let attributes = winit::window::Window::default_attributes()
            .with_title(&self.title)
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
        let compose_text = |is_allowed| {
            let proxy = self.proxy.clone();
            // Fails when the event loop has ended first, by an error of its own.
            move || drop(proxy.send_event(Wake::ComposeText(is_allowed)))
        };
        let (allow_composing, forbid_composing) = (compose_text(true), compose_text(false));
        let has_list = self.has_list;
        let stage = self.stage.clone();
        let add_choice = self.add_choice.take().expect("the window is opened once");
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
                let mut app = crate::draw(stage, plugins);
                loading::add_to(&mut app);
                #[cfg(target_os = "macos")]
                crate::busy_gpu::add_to(&mut app);
                add_choice(&mut app);
                app.insert_resource(WindowChanges(SyncCell::new(changes)))
                    .add_message::<ListEvent>()
                    .add_systems(First, follow_window);
                if has_list {
                    app.add_systems(OnEnter(Screen::List), allow_composing)
                        .add_systems(OnExit(Screen::List), forbid_composing);
                }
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

/// What a key press does in the song list.
fn list_event(event: &KeyEvent, code: KeyCode) -> Option<ListEvent> {
    match code {
        KeyCode::Escape => return (!event.repeat).then_some(ListEvent::Leave),
        KeyCode::Backspace => return Some(ListEvent::Erase),
        _ => {}
    }
    if let Some(input) = key_bindings::for_list(&code, event.repeat) {
        return Some(ListEvent::Input(input));
    }
    let text = event.text_with_all_modifiers()?;

    (!text.contains(char::is_control)).then(|| ListEvent::Text(text.into()))
}

/// Lets the window of an input method be below the search.
fn place_input_method(window: &winit::window::Window) {
    let size = window.inner_size();
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    // Like the camera, which shows `WINDOW_SIZE` as large as it fits in the middle.
    let scale = (width / f64::from(WINDOW_SIZE.x)).min(height / f64::from(WINDOW_SIZE.y));
    let left = (width - f64::from(WINDOW_SIZE.x) * scale) / 2.0;
    let top = (height - f64::from(WINDOW_SIZE.y) * scale) / 2.0;
    let area = PhysicalSize::new(width - left, f64::from(HEADER_HEIGHT) * scale);

    window.set_ime_cursor_area(PhysicalPosition::new(left, top), area);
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
    mut list_events: MessageWriter<ListEvent>,
    mut exit: MessageWriter<AppExit>,
) {
    let (entity, mut window) = window.into_inner();
    let is_hidden = *is_occluded || window.physical_width() == 0;
    let mut wait = if is_hidden { HIDDEN_FRAME_TIME } else { Duration::ZERO };
    loop {
        match changes.0.get().recv_timeout(mem::take(&mut wait)) {
            Ok(WindowChange::ListEvent(event)) => {
                list_events.write(event);
            }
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
