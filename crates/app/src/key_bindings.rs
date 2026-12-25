use ryg_player::InputKind;
use ryg_session::Step;
use web_time::Instant;

use crate::{Game, pause_menu::Choice, songs::ListInput};

/// What an event calls a physical key.
#[cfg(not(target_arch = "wasm32"))]
pub type Code = winit::keyboard::KeyCode;
#[cfg(target_arch = "wasm32")]
pub type Code = str;

/// The key of a lane.
pub struct Key {
    code: &'static Code,
    /// Its name on a US keyboard.
    pub label: &'static str,
}

#[cfg(not(target_arch = "wasm32"))]
macro_rules! code {
    ($code:ident) => {
        &winit::keyboard::KeyCode::$code
    };
}

/// winit has its names from the standard that defines the codes of browsers.
#[cfg(target_arch = "wasm32")]
macro_rules! code {
    ($code:ident) => {
        stringify!($code)
    };
}

macro_rules! key {
    ($code:ident, $label:literal) => {
        Key {
            code: code!($code),
            label: $label,
        }
    };
}

const FASTER: &Code = code!(ArrowUp);
const SLOWER: &Code = code!(ArrowDown);
const LOUDER: &Code = code!(ArrowRight);
const QUIETER: &Code = code!(ArrowLeft);
const PREVIOUS: &Code = code!(ArrowUp);
const NEXT: &Code = code!(ArrowDown);
const RESTART: &Code = code!(KeyR);
const PAUSE: &Code = code!(Escape);
const CHOOSE: [&Code; 2] = [code!(Enter), code!(NumpadEnter)];

const A: Key = key!(KeyA, "A");
const S: Key = key!(KeyS, "S");
const D: Key = key!(KeyD, "D");
const F: Key = key!(KeyF, "F");
const G: Key = key!(KeyG, "G");
const H: Key = key!(KeyH, "H");
const J: Key = key!(KeyJ, "J");
const K: Key = key!(KeyK, "K");
const L: Key = key!(KeyL, "L");
const SEMICOLON: Key = key!(Semicolon, ";");
const QUOTE: Key = key!(Quote, "'");
const Z: Key = key!(KeyZ, "Z");
const X: Key = key!(KeyX, "X");
const C: Key = key!(KeyC, "C");
const V: Key = key!(KeyV, "V");
const M: Key = key!(KeyM, "M");
const COMMA: Key = key!(Comma, ",");
const PERIOD: Key = key!(Period, ".");
const SLASH: Key = key!(Slash, "/");
const SPACE: Key = key!(Space, "SPC");

/// Keys from the leftmost lane to the rightmost. Up to ten lanes stay on the home row, with the space bar for the middle of
/// an odd number. With 8 lanes the first is the turntable of a 7-key chart, whose keys are those of 7 lanes. Charts for two
/// sides have the outermost lane of each as its turntable and spread the others over two rows per hand.
pub fn for_lane_count(lane_count: u8) -> Option<&'static [Key]> {
    Some(match lane_count {
        4 => &[D, F, J, K],
        5 => &[D, F, SPACE, J, K],
        6 => &[S, D, F, J, K, L],
        7 => &[S, D, F, SPACE, J, K, L],
        8 => &[A, S, D, F, SPACE, J, K, L],
        9 => &[A, S, D, F, SPACE, J, K, L, SEMICOLON],
        10 => &[A, S, D, F, G, H, J, K, L, SEMICOLON],
        12 => &[A, Z, S, X, D, C, COMMA, L, PERIOD, SEMICOLON, SLASH, QUOTE],
        16 => &[A, Z, S, X, D, C, F, V, M, K, COMMA, L, PERIOD, SEMICOLON, SLASH, QUOTE],
        _ => return None,
    })
}

/// What `code` does in the song list. `is_repeat` tells that the key has been held down for a while.
pub fn for_list(code: &Code, is_repeat: bool) -> Option<ListInput> {
    let keys = [
        (code!(ArrowUp), ListInput::Up),
        (code!(ArrowDown), ListInput::Down),
        (code!(ArrowLeft), ListInput::Left),
        (code!(ArrowRight), ListInput::Right),
        (code!(PageUp), ListInput::PageUp),
        (code!(PageDown), ListInput::PageDown),
        (code!(Home), ListInput::First),
        (code!(End), ListInput::Last),
        (code!(Enter), ListInput::Play),
        (code!(NumpadEnter), ListInput::Play),
        (code!(F2), ListInput::Order),
    ];
    let (_, input) = keys.into_iter().find(|(key, _)| *key == code)?;

    (!is_repeat || !matches!(input, ListInput::Play | ListInput::Order)).then_some(input)
}

/// Passes a key that went down or up at `at` on to the session. Tells whether the player leaves the song by it.
pub fn handle_key(game: &mut Game, code: &Code, kind: InputKind, at: Instant) -> bool {
    let Game { session, keys, choice } = game;
    if let Some(lane) = keys.iter().position(|key| key.code == code) {
        session.input(lane as u8, kind, at);
        return false;
    }
    if kind == InputKind::Release {
        return false;
    }
    if session.is_paused() {
        let chosen = match code {
            PREVIOUS => {
                *choice = choice.previous();
                return false;
            }
            NEXT => {
                *choice = choice.next();
                return false;
            }
            PAUSE => Choice::Resume,
            RESTART => Choice::Restart,
            _ if CHOOSE.contains(&code) => *choice,
            _ => return false,
        };
        match chosen {
            Choice::Resume => session.resume(at),
            Choice::Restart => session.restart(),
            Choice::Quit => return true,
        }
        return false;
    }
    match code {
        PAUSE if session.is_finished() => return true,
        PAUSE => {
            session.pause(at);
            *choice = Choice::Resume;
        }
        FASTER => session.change_speed(Step::Up),
        SLOWER => session.change_speed(Step::Down),
        LOUDER => session.change_volume(Step::Up),
        QUIETER => session.change_volume(Step::Down),
        RESTART => session.restart(),
        _ => {}
    }

    false
}
