//! The `.vcq` file: which clips each of the ten channels shows, and when.

use std::collections::BTreeMap;

use glam::Vec2;
use ryg_animation::{Animation, ClipId, Cue, Images, Play, Repeat};
use ryg_vfs::{FilePath, Vfs};
use tracing::warn;
use zerocopy::{
    FromBytes, Immutable, KnownLayout, Unaligned,
    little_endian::{I32, U32},
};

use crate::{Error, clip, name, take};

const STAGE: Vec2 = Vec2::new(800.0, 600.0);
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

/// Reads the timeline at `path` with its clips, if there is one. A clip that cannot be used is left out.
pub fn load(files: &Vfs, path: &FilePath) -> Result<Option<Animation>, Error> {
    let file = match files.read(path) {
        Err(ryg_vfs::Error::Missing(_)) => return Ok(None),
        file => file?,
    };
    let mut rest = &*file;
    let header: &Header = take(&mut rest)?;
    if header.signature != *b"VCQF" {
        return Err(Error::NotAnimation);
    }

    let mut clips = Vec::new();
    // `None` for those that cannot be used.
    let mut clip_ids: BTreeMap<FilePath, Option<ClipId>> = BTreeMap::new();
    let mut images = Images::default();
    let mut find_clip = |path: FilePath| {
        *clip_ids.entry(path).or_insert_with_key(|path| {
            let clip = clip::load(files, path, &mut images);
            clips.push(clip.inspect_err(|error| warn!("{path} is left out: {error}")).ok()?);
            Some(ClipId(clips.len() - 1))
        })
    };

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
                Some(repeat) => {
                    let name = name(take::<ClipName>(&mut rest)?);
                    // The extension it has there means nothing.
                    find_clip(path.sibling(&name).with_extension("vce")).map(|clip| Play { clip, repeat })
                }
                None => None,
            };
            cues.push(Cue {
                time: f64::from(cue.start.get()) / TICKS_PER_SECOND,
                play,
            });
        }
        channels.push(cues);
    }

    Ok(Some(Animation {
        stage: STAGE,
        channels,
        clips,
        cutaway: Vec::new(),
        images: images.images,
    }))
}
