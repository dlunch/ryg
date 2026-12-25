//! Format-independent model of an animation made of pictures. What it shows is a function of the time alone.

mod decoder;
mod images;
mod video;

use std::{array, iter, ops::Range, sync::Arc};

use glam::{UVec2, Vec2, Vec4};

pub use self::{
    decoder::{Change, Decoder, decode_image},
    images::{Images, MAX_IMAGE_SIZE},
    video::{Video, VideoError, VideoPlayer},
};

pub struct Animation {
    /// Size of what is seen. Positions count from its top left corner, down and to the right.
    pub stage: Vec2,
    /// The cues of each channel, sorted by time. A channel is drawn over those before it.
    pub channels: Vec<Vec<Cue>>,
    /// A channel that is shown in place of the others for a while, when something happens that the animation does not know of.
    pub cutaway: Vec<Cue>,
    pub clips: Vec<Clip>,
    pub images: Vec<ImageData>,
}

#[derive(Clone)]
pub enum ImageData {
    Still(ImageFile),
    /// An image that changes, independently of the clips that show it. It is not seen before the start and after the end.
    Video {
        video: Video,
        /// When the first picture is seen, in seconds.
        start: f64,
    },
}

#[derive(Clone)]
pub struct ImageFile {
    /// Of a bmp, jpg or png file.
    pub contents: Arc<[u8]>,
    /// Whether pixels that are black, and nothing but black, are not seen.
    pub is_black_transparent: bool,
}

/// When an image may be seen.
pub struct Appearance {
    pub image: ImageId,
    /// In seconds.
    pub time: Range<f64>,
}

/// Replaces what a channel shows.
pub struct Cue {
    /// In seconds.
    pub time: f64,
    /// `None` leaves the channel empty.
    pub play: Option<Play>,
}

#[derive(Clone, Copy)]
pub struct Play {
    pub clip: ClipId,
    pub repeat: Repeat,
}

/// Index in `Animation::clips`.
#[derive(Clone, Copy)]
pub struct ClipId(pub usize);

/// Index in `Animation::images`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ImageId(pub usize);

#[derive(Clone, Copy)]
pub enum Repeat {
    /// Nothing is shown after the end of the clip.
    Once,
    Loop,
}

pub struct Clip {
    /// Per second.
    pub frame_rate: u32,
    pub frame_count: u32,
    /// Each is drawn over those before it.
    pub layers: Vec<Layer>,
}

/// Position in a clip.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Frame(pub u32);

/// Something that moves. Nothing of it is seen before its first key.
pub struct Layer {
    pub content: Content,
    /// Sorted by start. The last of those with the same start counts.
    pub keys: Vec<Key>,
    /// The last frame in which it is seen, if that is not the last one of the clip.
    pub end: Option<Frame>,
}

pub enum Content {
    /// The whole stage in the color of the look.
    Fill,
    /// The look tells which one is seen. Those that are `None` are missing.
    Pictures(Vec<Option<Picture>>),
}

pub struct Picture {
    pub image: ImageId,
    /// In fractions of the image.
    pub part: Area,
    /// Left out at the edges of what is seen of the part, in fractions of the image, for the filter not to reach what is beyond them.
    pub margin: Vec2,
    pub filter: Filter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub origin: Vec2,
    pub size: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Nearest,
    Linear,
}

/// Holds until the next key.
pub struct Key {
    pub start: Frame,
    /// `None` hides the layer.
    pub look: Option<Look>,
}

pub struct Look {
    pub pose: Pose,
    /// Added to the pose for each frame since the start of the key.
    pub change: Pose,
    pub sequence: Sequence,
    pub blend: Blend,
}

#[derive(Clone, Copy, Default)]
pub struct Pose {
    /// Position on the stage.
    pub center: Vec2,
    /// From the center, before the rotation: top left, top right, bottom right, bottom left.
    pub corners: [Vec2; 4],
    /// Clockwise around the center.
    pub angle: Angle,
    /// What the quad shows, in fractions of the part of the picture. The image repeats beyond its edges.
    pub window: Area,
    /// Red, green, blue and alpha, from 0 to 1. The picture is multiplied by it.
    pub color: Vec4,
}

#[derive(Clone, Copy, Default)]
pub struct Angle {
    radians: f32,
}

/// Which picture of a layer is seen.
pub struct Sequence {
    /// Index of the picture at the start of the key.
    pub first: f32,
    /// Added to the index for each frame since then.
    pub step: f32,
    pub cycle: Cycle,
}

/// How a sequence goes on beyond the last picture.
#[derive(Clone, Copy)]
pub enum Cycle {
    /// Without a picture.
    Vanish,
    /// With the last picture.
    Hold,
    /// From the first picture.
    Loop,
    /// Back to the first picture, and forth again.
    PingPong,
}

/// The result is the sum of the drawn color and the color on the screen, each multiplied by its factor. Colors are taken as they are stored in image
/// files, not as linear light.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Blend {
    pub source: Factor,
    pub screen: Factor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Factor {
    Zero,
    One,
    SourceColor,
    OneMinusSourceColor,
    SourceAlpha,
    OneMinusSourceAlpha,
    ScreenColor,
    OneMinusScreenColor,
}

/// What there is to draw at one moment.
pub struct Quad {
    /// `None` is plain white.
    pub image: Option<ImageId>,
    pub filter: Filter,
    pub blend: Blend,
    pub color: Vec4,
    /// Top left, top right, bottom right, bottom left before the rotation. The image is not distorted within the triangles on either side of the
    /// diagonal from the first to the third.
    pub corners: [Vertex; 4],
}

#[derive(Clone, Copy)]
pub struct Vertex {
    /// On the stage.
    pub position: Vec2,
    /// In fractions of the image, which repeats beyond them.
    pub uv: Vec2,
}

impl Animation {
    /// What is seen `time` seconds after the start, in the order in which it is drawn.
    pub fn quads_at(&self, time: f64) -> Vec<Quad> {
        self.channels.iter().flat_map(|cues| self.channel_at(cues, time)).collect()
    }

    /// What is seen of the cutaway. The channels go on if that is nothing.
    pub fn cutaway_at(&self, time: f64) -> Vec<Quad> {
        self.channel_at(&self.cutaway, time)
    }

    /// Sorted by their starts.
    pub fn appearances(&self) -> Vec<Appearance> {
        let channels = self.channels.iter().chain([&self.cutaway]);
        let cues = channels.flat_map(|cues| {
            let ends = cues.iter().skip(1).map(|cue| cue.time).chain([f64::INFINITY]);
            iter::zip(cues, ends)
        });
        let plays = cues.filter_map(|(cue, end)| Some((cue.play?, cue.time..end)));
        let appearances = plays.flat_map(|(play, time)| {
            let images = self.clips[play.clip.0].images();
            images.map(move |image| Appearance { image, time: time.clone() })
        });
        let mut appearances: Vec<_> = appearances.collect();
        appearances.sort_by(|a, b| a.time.start.total_cmp(&b.time.start));

        appearances
    }

    fn channel_at(&self, cues: &[Cue], time: f64) -> Vec<Quad> {
        let Some(cue) = cues[..cues.partition_point(|cue| cue.time <= time)].last() else {
            return Vec::new();
        };
        let Some(play) = cue.play else { return Vec::new() };
        let clip = &self.clips[play.clip.0];
        let Some(frame) = clip.frame_at(time - cue.time, play.repeat) else {
            return Vec::new();
        };

        let quads = clip.layers.iter().filter_map(|layer| layer.quad_at(frame, self.stage));
        quads
            .filter(|quad| quad.image.is_none_or(|image| self.images[image.0].is_seen_at(time)))
            .collect()
    }
}

impl ImageData {
    fn is_seen_at(&self, time: f64) -> bool {
        match self {
            Self::Still(_) => true,
            Self::Video { video, start } => (0.0..video.duration()).contains(&(time - start)),
        }
    }
}

impl Clip {
    /// A single frame with an image, whose size is in pixels, in an area of the stage.
    pub fn still(image: ImageId, size: UVec2, area: Area) -> Self {
        let size = size.as_vec2();
        let (margin, filter) = if area.size == size {
            (Vec2::ZERO, Filter::Nearest)
        } else {
            (0.5 / size, Filter::Linear)
        };
        let picture = Picture {
            image,
            part: Area::WHOLE,
            margin,
            filter,
        };
        let look = Look {
            pose: Pose {
                center: area.origin + area.size / 2.0,
                corners: Area::WHOLE.corners().map(|corner| (corner - 0.5) * area.size),
                angle: Angle::default(),
                window: Area::WHOLE,
                color: Vec4::ONE,
            },
            change: Pose::default(),
            sequence: Sequence {
                first: 0.0,
                step: 0.0,
                cycle: Cycle::Hold,
            },
            blend: Blend::OVER,
        };

        Self {
            frame_rate: 1,
            frame_count: 1,
            layers: vec![Layer {
                content: Content::Pictures(vec![Some(picture)]),
                keys: vec![Key {
                    start: Frame(0),
                    look: Some(look),
                }],
                end: None,
            }],
        }
    }

    fn images(&self) -> impl Iterator<Item = ImageId> {
        let pictures = self.layers.iter().flat_map(|layer| match &layer.content {
            Content::Fill => &[],
            Content::Pictures(pictures) => pictures.as_slice(),
        });

        pictures.flatten().map(|picture| picture.image)
    }

    fn frame_at(&self, elapsed: f64, repeat: Repeat) -> Option<Frame> {
        let frame = (elapsed * f64::from(self.frame_rate)) as u64;
        let count = u64::from(self.frame_count);
        let frame = match repeat {
            Repeat::Once => frame,
            Repeat::Loop => frame.checked_rem(count)?,
        };

        (frame < count).then_some(Frame(frame as u32))
    }
}

impl Layer {
    fn quad_at(&self, frame: Frame, stage: Vec2) -> Option<Quad> {
        if self.end.is_some_and(|end| frame > end) {
            return None;
        }
        let key = self.keys[..self.keys.partition_point(|key| key.start <= frame)].last()?;
        let look = key.look.as_ref()?;
        let elapsed = (frame.0 - key.start.0) as f32;
        let pose = look.pose.after(&look.change, elapsed);
        let color = pose.color.clamp(Vec4::ZERO, Vec4::ONE);

        Some(match &self.content {
            Content::Fill => Quad {
                image: None,
                filter: Filter::Nearest,
                blend: Blend::REPLACE,
                color,
                corners: Area::WHOLE.corners().map(|uv| Vertex { position: uv * stage, uv }),
            },
            Content::Pictures(pictures) => {
                let picture = pictures[look.sequence.index_after(elapsed, pictures.len())?].as_ref()?;
                let seen = Area {
                    origin: picture.part.origin + pose.window.origin * picture.part.size + picture.margin,
                    size: pose.window.size * picture.part.size - 2.0 * picture.margin,
                };
                let uv = seen.corners();
                Quad {
                    image: Some(picture.image),
                    filter: picture.filter,
                    blend: look.blend,
                    color,
                    corners: array::from_fn(|corner| Vertex {
                        position: pose.center + pose.angle.rotate(pose.corners[corner]),
                        uv: uv[corner],
                    }),
                }
            }
        })
    }
}

impl Area {
    pub const WHOLE: Self = Self {
        origin: Vec2::ZERO,
        size: Vec2::ONE,
    };

    /// Top left, top right, bottom right, bottom left.
    fn corners(&self) -> [Vec2; 4] {
        [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y].map(|corner| self.origin + corner * self.size)
    }
}

impl Pose {
    fn after(&self, change: &Self, frames: f32) -> Self {
        Self {
            center: self.center + change.center * frames,
            corners: array::from_fn(|corner| self.corners[corner] + change.corners[corner] * frames),
            angle: Angle {
                radians: self.angle.radians + change.angle.radians * frames,
            },
            window: Area {
                origin: self.window.origin + change.window.origin * frames,
                size: self.window.size + change.window.size * frames,
            },
            color: self.color + change.color * frames,
        }
    }
}

impl Angle {
    pub fn from_degrees(degrees: f32) -> Self {
        Self {
            radians: degrees.to_radians(),
        }
    }

    fn rotate(self, point: Vec2) -> Vec2 {
        Vec2::from_angle(self.radians).rotate(point)
    }
}

impl Sequence {
    /// Which of `count` pictures is seen.
    fn index_after(&self, frames: f32, count: usize) -> Option<usize> {
        // Steps are rounded fractions such as 0.142857, seven of which would fall short of the next picture.
        const TOLERANCE: f32 = 0.001;

        let last = count.checked_sub(1)? as i64;
        let index = (self.first + self.step * frames + TOLERANCE).floor() as i64;
        let index = match self.cycle {
            Cycle::Vanish => index.max(0),
            Cycle::Hold => index.clamp(0, last),
            Cycle::Loop => index.rem_euclid(last + 1),
            Cycle::PingPong => {
                let index = index.rem_euclid((2 * last).max(1));
                index.min(2 * last - index)
            }
        };

        (index <= last).then_some(index as usize)
    }
}

impl Blend {
    pub const REPLACE: Self = Self {
        source: Factor::One,
        screen: Factor::Zero,
    };
    pub const OVER: Self = Self {
        source: Factor::SourceAlpha,
        screen: Factor::OneMinusSourceAlpha,
    };
}
