//! The keyboard in a browser. A page has one thread, so a slow frame holds up its events, but they tell when they happened, and
//! keys are judged by that.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use bevy::{prelude::*, window::RawHandleWrapper, winit::WINIT_WINDOWS};
use ryg_player::InputKind;
use ryg_session::Session;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Event, HtmlCanvasElement, KeyboardEvent};
use web_time::Instant;
use winit::platform::web::WindowExtWebSys;

use crate::key_bindings::Key;

/// Listens to the canvas of the window as soon as there is one.
pub fn listen_to_window(session: Arc<Mutex<Session>>, keys: &'static [Key]) -> impl Fn(On<Add<RawHandleWrapper>>) {
    move |window| {
        let canvas = WINIT_WINDOWS.with_borrow(|windows| windows.get_window(window.entity)?.canvas());
        listen(&canvas.expect("the window has just got its canvas"), &session, keys);
    }
}

fn listen(canvas: &HtmlCanvasElement, session: &Arc<Mutex<Session>>, keys: &'static [Key]) {
    // The browser keeps the listener for as long as it likes after the canvas is gone, which must not keep the sound going.
    let session = Arc::downgrade(session);
    let listener = Closure::<dyn Fn(Event)>::new(move |event: Event| {
        let at = time_of(&event);
        let Some(session) = session.upgrade() else {
            return;
        };
        let mut session = session.lock().expect("a panic ends the game");
        let kind = match event.type_().as_str() {
            "keydown" => InputKind::Press,
            "keyup" => InputKind::Release,
            // The canvas is not told about keys released while it has no focus.
            _ => return session.release_all(at),
        };
        let event = event.unchecked_into::<KeyboardEvent>();
        if event.repeat() {
            return;
        }
        if let Some(lane) = keys.iter().position(|key| key.code == event.code()) {
            session.input(lane as u8, kind, at);
        }
    })
    .into_js_value();

    for event in ["keydown", "keyup", "blur"] {
        canvas
            .add_event_listener_with_callback(event, listener.unchecked_ref())
            .expect("listeners can be added");
    }
}

fn time_of(event: &Event) -> Instant {
    let performance = web_sys::window().and_then(|window| window.performance()).expect("this runs in a page");
    let age = Duration::try_from_secs_f64((performance.now() - event.time_stamp()) / 1000.0).unwrap_or_default();

    Instant::now() - age
}

pub fn exit_on_escape(keys: Res<ButtonInput<KeyCode>>, mut exit: MessageWriter<AppExit>) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
}
