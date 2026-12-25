//! The keyboard in a browser. A page has one thread, so a slow frame holds up its events, but they tell when they happened, and
//! keys are judged by that.

use std::{sync::Arc, time::Duration};

use bevy::{prelude::*, window::RawHandleWrapper, winit::WINIT_WINDOWS};
use ryg_player::InputKind;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Event, HtmlCanvasElement, KeyboardEvent};
use web_time::Instant;
use winit::platform::web::WindowExtWebSys;

use crate::{Act, Stage, key_bindings};

/// Listens to the canvas of the window as soon as there is one.
pub fn listen_to_window(stage: Stage) -> impl Fn(On<Add<RawHandleWrapper>>) {
    move |window| {
        let canvas = WINIT_WINDOWS.with_borrow(|windows| windows.get_window(window.entity)?.canvas());
        listen(&canvas.expect("the window has just got its canvas"), &stage);
    }
}

fn listen(canvas: &HtmlCanvasElement, stage: &Stage) {
    // The browser keeps the listener for as long as it likes after the canvas is gone, which must not keep the sound going.
    let stage = Arc::downgrade(stage);
    let listener = Closure::<dyn Fn(Event)>::new(move |event: Event| {
        let at = time_of(&event);
        let Some(stage) = stage.upgrade() else {
            return;
        };
        let mut stage = stage.lock().expect("a panic ends the game");
        let Act::Playing(game) = &mut *stage else {
            return;
        };
        let kind = match event.type_().as_str() {
            "keydown" => InputKind::Press,
            "keyup" => InputKind::Release,
            // The canvas is not told about keys released while it has no focus.
            _ => return game.session.release_all(at),
        };
        let event = event.unchecked_into::<KeyboardEvent>();
        if event.repeat() {
            return;
        }
        key_bindings::handle_key(game, &event.code(), kind, at);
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
