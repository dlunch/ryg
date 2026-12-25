/// A physical key.
pub struct Key {
    #[cfg(not(target_arch = "wasm32"))]
    pub code: winit::keyboard::KeyCode,
    /// The `code` of its events.
    #[cfg(target_arch = "wasm32")]
    pub code: &'static str,
    /// Its name on a US keyboard.
    pub label: &'static str,
}

macro_rules! key {
    ($code:ident, $label:literal) => {
        Key {
            #[cfg(not(target_arch = "wasm32"))]
            code: winit::keyboard::KeyCode::$code,
            // winit has the names from the standard that defines the codes of browsers.
            #[cfg(target_arch = "wasm32")]
            code: stringify!($code),
            label: $label,
        }
    };
}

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
