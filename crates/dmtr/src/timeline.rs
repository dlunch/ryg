//! The `.vcq` file: which clips each of the ten channels shows, and when.

use ryg_animation::{ClipId, Cue, Play, Repeat};
use zerocopy::{
    FromBytes, Immutable, KnownLayout, Unaligned,
    little_endian::{I32, U32},
};

use crate::{Error, name, take};

const CHANNEL_COUNT: usize = 10;
/// Unit of the positions in the timeline, whatever the frame rate of the clips.
const TICKS_PER_SECOND: f64 = 60.0;

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Header {
    signature: [u8; 4],
    _version: U32,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct ChannelHeader {
    _size: U32,
    cue_count: U32,
}

/// The name of a clip comes after it, except for `STOP`.
#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct CueHeader {
    start: I32,
    kind: U32,
}

type ClipName = [u8; 128];

const STOP: u32 = 1;
const PLAY_ONCE: u32 = 2;
const PLAY_LOOP: u32 = 3;

/// Returns the cues of each channel. `find_clip` looks up a clip by the name of its file, of which the extension has no meaning.
pub fn parse(file: &[u8], mut find_clip: impl FnMut(&[u8]) -> Option<ClipId>) -> Result<Vec<Vec<Cue>>, Error> {
    let mut rest = file;
    let header: &Header = take(&mut rest)?;
    if header.signature != *b"VCQF" {
        return Err(Error::NotAnimation);
    }

    let mut channels = Vec::new();
    for _ in 0..CHANNEL_COUNT {
        let channel: &ChannelHeader = take(&mut rest)?;
        let mut cues = Vec::new();
        for _ in 0..channel.cue_count.get() {
            let cue: &CueHeader = take(&mut rest)?;
            let repeat = match cue.kind.get() {
                STOP => None,
                PLAY_ONCE => Some(Repeat::Once),
                PLAY_LOOP => Some(Repeat::Loop),
                kind => return Err(Error::UnknownCue(kind)),
            };
            let play = match repeat {
                Some(repeat) => find_clip(name(take::<ClipName>(&mut rest)?)).map(|clip| Play { clip, repeat }),
                None => None,
            };
            cues.push(Cue {
                time: f64::from(cue.start.get()) / TICKS_PER_SECOND,
                play,
            });
        }
        channels.push(cues);
    }

    Ok(channels)
}
