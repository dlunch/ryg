//! The pictures that are shown along a chart.

use std::iter;

use glam::{UVec2, Vec2};
use ryg_animation::{Animation, Area, Clip, ClipId, Cue, ImageId, Images, Play, Repeat};
use ryg_chart::Timing;
use ryg_vfs::{FilePath, Vfs};

use crate::{
    picture_paths,
    source::{Channel, Object, ObjectId, Source, channel},
};

/// Smaller pictures are at the top of a canvas of this size, in the middle.
const CANVAS: UVec2 = UVec2::splat(256);

/// The paths of the pictures in use.
pub fn files(source: &Source, path: &FilePath) -> Vec<Vec<FilePath>> {
    let objects = [channel::BASE, channel::LAYER, channel::MISS].map(|channel| source.objects(channel));
    let ids = objects.iter().flatten().map(|object| object.id);

    ids.chain(iter::once(ObjectId::DEFAULT_MISS))
        .filter_map(|id| Some(picture_paths(path, source.bmps.get(&id)?)))
        .collect()
}

/// The animation of the chart at `path`, or `None` if it has none or none that can be shown.
pub fn load(files: &Vfs, path: &FilePath, source: &Source, timing: &Timing) -> Option<Animation> {
    let mut images = Images::default();
    let mut play = |id, is_black_transparent| {
        let paths = picture_paths(path, source.bmps.get(&id)?);
        let image = images.add(files, files.existing(&paths), is_black_transparent)?;
        // Each image has a clip.
        Some(Play {
            clip: ClipId(image.0),
            repeat: Repeat::Loop,
        })
    };
    let mut cues = |channel: Channel, is_black_transparent| -> Vec<Cue> {
        let cue = |object: Object| Cue {
            time: timing.time_at(object.beat),
            play: play(object.id, is_black_transparent),
        };
        source.objects(channel).into_iter().map(cue).collect()
    };

    let channels = vec![cues(channel::BASE, false), cues(channel::LAYER, true)];
    if channels.iter().flatten().all(|cue| cue.play.is_none()) {
        return None;
    }
    let mut cutaway = cues(channel::MISS, false);
    if let Some(default) = play(ObjectId::DEFAULT_MISS, false) {
        cutaway.insert(
            0,
            Cue {
                time: f64::NEG_INFINITY,
                play: Some(default),
            },
        );
    }

    let canvas = |size: UVec2| if size.cmple(CANVAS).all() { CANVAS } else { size };
    let stage = images.sizes.iter().fold(UVec2::ZERO, |stage, size| stage.max(canvas(*size))).as_vec2();
    let clips = images.sizes.iter().enumerate().map(|(image, &size)| {
        let canvas = canvas(size).as_vec2();
        let scale = (stage / canvas).min_element();
        let origin = (stage - canvas * scale) / 2.0;
        let left = (canvas.x - size.x as f32) / 2.0;
        let area = Area {
            origin: origin + Vec2::new(left, 0.0) * scale,
            size: size.as_vec2() * scale,
        };
        Clip::still(ImageId(image), size, area)
    });

    Some(Animation {
        stage,
        channels,
        cutaway,
        clips: clips.collect(),
        images: images.files,
    })
}
