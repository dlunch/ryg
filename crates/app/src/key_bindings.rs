use bevy::prelude::KeyCode::{self, *};

/// The physical key of a lane and its name on a US keyboard.
pub type LaneKey = (KeyCode, &'static str);

/// Keys from the leftmost lane to the rightmost. Up to ten lanes stay on the home row, with the space bar for the middle of
/// an odd number. With 8 lanes the first is the turntable of a 7-key chart, whose keys are those of 7 lanes. Charts for two
/// sides have the outermost lane of each as its turntable and spread the others over two rows per hand.
pub fn for_lane_count(lane_count: u8) -> Option<&'static [LaneKey]> {
    Some(match lane_count {
        4 => &[(KeyD, "D"), (KeyF, "F"), (KeyJ, "J"), (KeyK, "K")],
        5 => &[(KeyD, "D"), (KeyF, "F"), (Space, "SPC"), (KeyJ, "J"), (KeyK, "K")],
        6 => &[(KeyS, "S"), (KeyD, "D"), (KeyF, "F"), (KeyJ, "J"), (KeyK, "K"), (KeyL, "L")],
        7 => &[
            (KeyS, "S"),
            (KeyD, "D"),
            (KeyF, "F"),
            (Space, "SPC"),
            (KeyJ, "J"),
            (KeyK, "K"),
            (KeyL, "L"),
        ],
        8 => &[
            (KeyA, "A"),
            (KeyS, "S"),
            (KeyD, "D"),
            (KeyF, "F"),
            (Space, "SPC"),
            (KeyJ, "J"),
            (KeyK, "K"),
            (KeyL, "L"),
        ],
        9 => &[
            (KeyA, "A"),
            (KeyS, "S"),
            (KeyD, "D"),
            (KeyF, "F"),
            (Space, "SPC"),
            (KeyJ, "J"),
            (KeyK, "K"),
            (KeyL, "L"),
            (Semicolon, ";"),
        ],
        10 => &[
            (KeyA, "A"),
            (KeyS, "S"),
            (KeyD, "D"),
            (KeyF, "F"),
            (KeyG, "G"),
            (KeyH, "H"),
            (KeyJ, "J"),
            (KeyK, "K"),
            (KeyL, "L"),
            (Semicolon, ";"),
        ],
        12 => &[
            (KeyA, "A"),
            (KeyZ, "Z"),
            (KeyS, "S"),
            (KeyX, "X"),
            (KeyD, "D"),
            (KeyC, "C"),
            (Comma, ","),
            (KeyL, "L"),
            (Period, "."),
            (Semicolon, ";"),
            (Slash, "/"),
            (Quote, "'"),
        ],
        16 => &[
            (KeyA, "A"),
            (KeyZ, "Z"),
            (KeyS, "S"),
            (KeyX, "X"),
            (KeyD, "D"),
            (KeyC, "C"),
            (KeyF, "F"),
            (KeyV, "V"),
            (KeyM, "M"),
            (KeyK, "K"),
            (Comma, ","),
            (KeyL, "L"),
            (Period, "."),
            (Semicolon, ";"),
            (Slash, "/"),
            (Quote, "'"),
        ],
        _ => return None,
    })
}
