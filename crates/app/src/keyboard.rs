//! The keyboard in a browser, where bevy owns the canvas.

use std::sync::{Arc, Mutex};

use bevy::{
    input::{
        ButtonState,
        keyboard::{KeyboardFocusLost, KeyboardInput},
    },
    prelude::*,
};
use ryg_player::InputKind;
use ryg_session::Session;
use web_time::Instant;

use crate::Song;

pub fn read_keys(session: Arc<Mutex<Session>>) -> impl FnMut(Res<Song>, MessageReader<KeyboardInput>, MessageReader<KeyboardFocusLost>) {
    move |song, mut key_events, mut focus_losses| {
        let mut session = session.lock().expect("a panic ends the game");
        let now = Instant::now();
        for event in key_events.read().filter(|event| !event.repeat) {
            let Some(lane) = song.keys.iter().position(|key| key.code == event.key_code) else {
                continue;
            };
            let kind = match event.state {
                ButtonState::Pressed => InputKind::Press,
                ButtonState::Released => InputKind::Release,
            };
            session.input(lane as u8, kind, now);
        }
        // The canvas is not told about keys released while it has no focus.
        if focus_losses.read().count() > 0 {
            session.release_all(now);
        }
    }
}

pub fn exit_on_escape(keys: Res<ButtonInput<KeyCode>>, mut exit: MessageWriter<AppExit>) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
}
