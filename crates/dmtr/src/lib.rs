//! DJMax Trilogy songs: `.pt` patterns with their sounds, and the animations that are shown with them.

mod chart;
mod clip;
mod movie;
mod pattern;
mod timeline;

use encoding_rs::EUC_KR;
use glam::Vec2;
use zerocopy::{FromBytes, Immutable, KnownLayout, Unaligned};

pub use self::chart::{is_pattern_file, load, loading_scene, pattern_files, scan};

/// Size of what an animation shows.
const STAGE: Vec2 = Vec2::new(800.0, 600.0);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unexpected end of the file")]
    Truncated,
    #[error("not a pattern file")]
    NotPattern,
    #[error("unknown pattern version {0:#x}")]
    UnknownVersion(u16),
    #[error("unknown pattern event {0}")]
    UnknownEvent(u8),
    #[error("a pattern of {ticks} ticks cannot be divided into measures of {ticks_per_measure}")]
    InvalidLength { ticks: u32, ticks_per_measure: u16 },
    #[error("invalid tempo {0}")]
    InvalidTempo(f32),
    #[error("not a timeline or clip file")]
    NotAnimation,
    #[error("unknown clip version {0:#x}")]
    UnknownClipVersion(u32),
    #[error("unknown timeline cue {0}")]
    UnknownCue(u32),
    #[error("unknown picture cycle {0}")]
    UnknownCycle(u32),
    #[error("unknown blend factor {0}")]
    UnknownBlendFactor(u32),
    #[error(transparent)]
    File(#[from] ryg_vfs::Error),
}

/// Takes a value off the front of `rest`.
fn take<'a, T: FromBytes + KnownLayout + Immutable + Unaligned>(rest: &mut &'a [u8]) -> Result<&'a T, Error> {
    let (value, next) = T::ref_from_prefix(rest).map_err(|_| Error::Truncated)?;
    *rest = next;

    Ok(value)
}

/// The name in a field of a fixed size. What comes after its end has no meaning.
fn name(field: &[u8]) -> String {
    let name = field.split(|byte| *byte == 0).next().unwrap_or_default();

    EUC_KR.decode_without_bom_handling(name).0.into_owned()
}
