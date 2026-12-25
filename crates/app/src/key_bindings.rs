use ryg_player::InputKind;
use ryg_session::{Session, Step};
use web_time::Instant;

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
const RESTART: &Code = code!(KeyR);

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

/// Passes a key that went down or up at `at` on to the session.
pub fn handle_key(session: &mut Session, lane_keys: &[Key], code: &Code, kind: InputKind, at: Instant) {
    if let Some(lane) = lane_keys.iter().position(|key| key.code == code) {
        session.input(lane as u8, kind, at);
        return;
    }
    if kind == InputKind::Release {
        return;
    }
    match code {
        FASTER => session.change_speed(Step::Up),
        SLOWER => session.change_speed(Step::Down),
        LOUDER => session.change_volume(Step::Up),
        QUIETER => session.change_volume(Step::Down),
        RESTART => session.restart(),
        _ => {}
    }
}
