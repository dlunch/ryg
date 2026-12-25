//! The pictures and videos that are shown along a chart.

use std::iter;

use glam::{UVec2, Vec2};
use ryg_animation::{Animation, Area, Clip, ClipId, Cue, ImageData, ImageId, Images, Play, Repeat};
use ryg_chart::Timing;
use ryg_vfs::{FilePath, Vfs};

use crate::{
    IMAGE_EXTENSIONS, VIDEO_EXTENSIONS,
    source::{Channel, Object, ObjectId, Source, channel},
    visual_alternatives,
};

/// Smaller pictures are at the top of a canvas of this size, in the middle.
const CANVAS: UVec2 = UVec2::splat(256);

/// The paths of the pictures and videos in use.
pub fn files(source: &Source, path: &FilePath) -> Vec<Vec<FilePath>> {
    let objects = [channel::BASE, channel::LAYER, channel::MISS].map(|channel| source.objects(channel));
    let ids = objects.iter().flatten().map(|object| object.id);

    ids.chain(iter::once(ObjectId::DEFAULT_MISS))
        .filter_map(|id| Some(candidates(path, source.bmps.get(&id)?)))
        .collect()
}

/// The paths that may hold what is called `name`. A video goes before a picture if neither has the name itself.
fn candidates(path: &FilePath, name: &str) -> Vec<FilePath> {
    visual_alternatives(path, name, &[VIDEO_EXTENSIONS, IMAGE_EXTENSIONS].concat())
}

/// The animation of the chart at `path`, or `None` if it has none or none that can be shown.
pub fn load(files: &Vfs, path: &FilePath, source: &Source, timing: &Timing) -> Option<Animation> {
    let mut images = Images::default();
    let mut add = |id, channel, start| {
        let paths = candidates(path, source.bmps.get(&id)?);
        let file = files.existing(&paths);
        if !VIDEO_EXTENSIONS.contains(&file.extension().as_str()) {
            return images.add(files, file, channel == channel::LAYER);
        }

        // When a miss is to be shown is not known in advance.
        if channel == channel::MISS {
            None
        } else {
            images.add_video(files, file, start)
        }
    };
    // Each image has a clip.
    let play = |image: ImageId| Play {
        clip: ClipId(image.0),
        repeat: Repeat::Loop,
    };
    let mut cues = |channel: Channel| -> Vec<Cue> {
        let cue = |object: Object| {
            let time = timing.time_at(object.beat);
            Cue {
                time,
                play: add(object.id, channel, time).map(play),
            }
        };
        source.objects(channel).into_iter().map(cue).collect()
    };

    let mut channels = [cues(channel::BASE), cues(channel::LAYER)];
    if channels.iter().flatten().all(|cue| cue.play.is_none()) {
        return None;
    }
    let mut cutaway = cues(channel::MISS);
    if let Some(default) = add(ObjectId::DEFAULT_MISS, channel::MISS, f64::NEG_INFINITY) {
        cutaway.insert(
            0,
            Cue {
                time: f64::NEG_INFINITY,
                play: Some(play(default)),
            },
        );
    }
    for channel in &mut channels {
        end_videos(channel, &images.images);
    }

    let canvases = iter::zip(&images.images, &images.sizes).map(|(image, &size)| match image {
        ImageData::Still(_) if size.cmple(CANVAS).all() => CANVAS,
        _ => size,
    });
    let canvases: Vec<_> = canvases.collect();
    let stage = canvases.iter().fold(UVec2::ZERO, |stage, canvas| stage.max(*canvas)).as_vec2();
    let clips = iter::zip(&canvases, &images.sizes).enumerate().map(|(image, (canvas, &size))| {
        let canvas = canvas.as_vec2();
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
        channels: channels.into(),
        cutaway,
        clips: clips.collect(),
        images: images.images,
    })
}

/// Clears the channel at the end of each video, unless something else is shown before.
fn end_videos(channel: &mut Vec<Cue>, images: &[ImageData]) {
    for index in (0..channel.len()).rev() {
        let Some(play) = channel[index].play else { continue };
        let ImageData::Video { video, start } = &images[play.clip.0] else {
            continue;
        };
        let end = start + video.duration();
        if channel.get(index + 1).is_none_or(|next| end < next.time) {
            channel.insert(index + 1, Cue { time: end, play: None });
        }
    }
}
