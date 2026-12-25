//! The `.vce` file, and `.vci` for one with a movie: layers of pictures, each with the keys that move it. Everything after the header is masked.

use std::{array, iter};

use glam::{UVec2, Vec2, Vec4};
use ryg_animation::{Angle, Area, Blend, Clip, Content, Cycle, Factor, Filter, Frame, ImageId, Images, Key, Layer, Look, Picture, Pose, Sequence};
use ryg_vfs::{FilePath, Vfs};
use zerocopy::{
    FromBytes, Immutable, KnownLayout, Unaligned,
    little_endian::{F32, I16, U16, U32},
};

use crate::{Error, STAGE, name, take};

const VERSION: u32 = 0x201;
/// Sum of the characters of `VCMF2.01`, the signature and the version.
const FIRST_MASK: u8 = 237;

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Header {
    signature: [u8; 4],
    version: U32,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct ClipHeader {
    kind: U32,
    frame_rate: U32,
    frame_count: U32,
    layer_count: U32,
    _reserved: [U32; 3],
}

/// Kinds of clips whose layers have a header each, for the menus of the game.
const KINDS_WITH_LAYER_HEADERS: [u32; 2] = [2, 3];

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct LayerHeader {
    name: [u8; 64],
    _for_menus: [u8; 28],
}

/// Name of a layer that shows a movie in place of its pictures.
const MOVIE_LAYER: &str = "#MOVIE#";

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct RawPicture {
    file_name: [u8; 128],
    /// Left, top, right and bottom in texels of the texture, whose sides the game stretches to powers of two.
    part: [I16; 4],
    is_smooth: U32,
}

/// `RawPicture::part` for all of it.
const WHOLE_PICTURE: [i16; 4] = [-1; 4];

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct RawKey {
    frame: U32,
    /// Comes after a key with values and the same frame, and tells how much to add to them per frame.
    is_change: U16,
    is_visible: U16,
    center: [F32; 2],
    /// Left, top, width and height.
    window: [F32; 4],
    _second_window: [F32; 4],
    corners_x: [F32; 4],
    corners_y: [F32; 4],
    picture: F32,
    cycle: U32,
    step: F32,
    degrees: F32,
    /// Up to 255.
    color: [F32; 4],
    source_factor: U32,
    screen_factor: U32,
    _texture_mode: U32,
}

/// What a larger step stands for is not known. The game takes it as none.
const MAX_STEP: f32 = 100_000.0;

/// Reads the clip at `path`, and its pictures into `images`. A picture that cannot be used is left out. The movie is one of the `images`.
pub fn load(files: &Vfs, path: &FilePath, images: &mut Images, movie: Option<ImageId>) -> Result<Clip, Error> {
    let file = files.read(path)?;
    let (header, body) = Header::ref_from_prefix(&file).map_err(|_| Error::Truncated)?;
    if header.signature != *b"VCMF" {
        return Err(Error::NotAnimation);
    }
    let version = header.version.get();
    if version != VERSION {
        return Err(Error::UnknownClipVersion(version));
    }
    let body = unmask(body);
    let mut rest = body.as_slice();

    let clip: &ClipHeader = take(&mut rest)?;
    let mut layers = Vec::new();
    for index in 0..clip.layer_count.get() {
        let movie = if KINDS_WITH_LAYER_HEADERS.contains(&clip.kind.get()) {
            let header: &LayerHeader = take(&mut rest)?;
            movie.filter(|_| name(&header.name) == MOVIE_LAYER)
        } else {
            None
        };
        let pictures: &[RawPicture] = take_counted(&mut rest)?;
        let (mut keys, end) = parse_keys(take_counted(&mut rest)?)?;
        if let Some(movie) = movie {
            letterbox(&mut keys, images.sizes[movie.0]);
        }
        let mut load = |picture: &RawPicture| {
            let image = movie.or_else(|| picture.load(files, path, images))?;
            Some(picture.show(image, images.sizes[image.0]))
        };
        let content = match index {
            0 => Content::Fill,
            _ => Content::Pictures(pictures.iter().map(&mut load).collect()),
        };
        layers.push(Layer { content, keys, end });
    }

    Ok(Clip {
        frame_rate: clip.frame_rate.get(),
        frame_count: clip.frame_count.get(),
        layers,
    })
}

/// The mask is made of the low bytes of the table for CRC-32, which the checksums of single bytes tell.
fn unmask(data: &[u8]) -> Vec<u8> {
    let mask: [u8; 256] = array::from_fn(|index| crc32fast::hash(&[!(index as u8).wrapping_add(FIRST_MASK)]) as u8);

    iter::zip(data, mask.iter().cycle()).map(|(byte, mask)| byte ^ mask).collect()
}

/// Items after their number.
fn take_counted<'a, T: FromBytes + KnownLayout + Immutable + Unaligned>(rest: &mut &'a [u8]) -> Result<&'a [T], Error> {
    let count: &U32 = take(rest)?;
    let (items, next) = <[T]>::ref_from_prefix_with_elems(rest, count.get() as usize).map_err(|_| Error::Truncated)?;
    *rest = next;

    Ok(items)
}

/// Joins the values and the changes. Returns the last frame too if there is one.
fn parse_keys(keys: &[RawKey]) -> Result<(Vec<Key>, Option<Frame>), Error> {
    let mut parsed = Vec::new();
    let mut rest = keys.iter().peekable();
    while let Some(values) = rest.next() {
        let start = Frame(values.frame.get());
        let change = rest.next_if(|next| next.is_change != 0 && next.frame == values.frame);
        // Values that nothing comes after only mark the end, unless there is nothing else.
        if change.is_none() && rest.peek().is_none() && !parsed.is_empty() {
            return Ok((parsed, Some(start)));
        }
        parsed.push(Key {
            start,
            // The rest of a hidden key may be garbage.
            look: if values.is_visible != 0 { Some(values.look(change)?) } else { None },
        });
    }

    Ok((parsed, None))
}

/// Makes the quads, which are as large as the stage, less high for a movie to keep its aspect ratio.
fn letterbox(keys: &mut [Key], movie_size: UVec2) {
    let movie_size = movie_size.as_vec2();
    let scale = Vec2::new(1.0, (movie_size.y / movie_size.x) / (STAGE.y / STAGE.x));
    for look in keys.iter_mut().filter_map(|key| key.look.as_mut()) {
        for pose in [&mut look.pose, &mut look.change] {
            pose.corners = pose.corners.map(|corner| corner * scale);
        }
    }
}

impl RawPicture {
    fn load(&self, files: &Vfs, clip: &FilePath, images: &mut Images) -> Option<ImageId> {
        let file_name = name(&self.file_name);
        let path = clip.sibling(&file_name);
        let path = if file_name.contains('.') { path } else { path.with_extension("bmp") };

        images.add(files, &path, false)
    }

    fn show(&self, image: ImageId, size: UVec2) -> Picture {
        let texture_size = size.map(u32::next_power_of_two).as_vec2();
        let [left, top, right, bottom] = match self.part.map(I16::get) {
            WHOLE_PICTURE => [0.0, 0.0, texture_size.x, texture_size.y],
            part => part.map(f32::from),
        };
        let is_smooth = self.is_smooth != 0;
        let half_texel = if is_smooth { Vec2::splat(0.5) } else { Vec2::ZERO };

        Picture {
            image,
            // The game leaves out half a texel at the edges of the part and again at those of what is seen of it.
            part: Area {
                origin: (Vec2::new(left, top) + half_texel) / texture_size,
                size: (Vec2::new(right - left, bottom - top) - 2.0 * half_texel) / texture_size,
            },
            margin: half_texel / texture_size,
            filter: if is_smooth { Filter::Linear } else { Filter::Nearest },
        }
    }
}

impl RawKey {
    fn look(&self, change: Option<&Self>) -> Result<Look, Error> {
        let first = number(self.picture);
        let sequence = match change {
            None => Sequence {
                first,
                step: 0.0,
                cycle: Cycle::Vanish,
            },
            Some(change) => {
                let step = Some(number(change.step)).filter(|step| *step <= MAX_STEP).unwrap_or_default();
                let (step, cycle) = match change.cycle.get() {
                    0 | 1 => (number(change.picture), Cycle::Vanish),
                    2 => (step, Cycle::Hold),
                    3 => (step, Cycle::Loop),
                    4 => (-step, Cycle::Loop),
                    5 => (step, Cycle::PingPong),
                    cycle => return Err(Error::UnknownCycle(cycle)),
                };
                Sequence { first, step, cycle }
            }
        };

        Ok(Look {
            pose: self.pose(),
            change: change.map(Self::pose).unwrap_or_default(),
            sequence,
            blend: blend(self.source_factor.get(), self.screen_factor.get())?,
        })
    }

    fn pose(&self) -> Pose {
        let [left, top, width, height] = self.window.map(number);

        Pose {
            center: Vec2::from_array(self.center.map(number)),
            corners: array::from_fn(|corner| Vec2::new(number(self.corners_x[corner]), number(self.corners_y[corner]))),
            angle: Angle::from_degrees(number(self.degrees)),
            window: Area {
                origin: Vec2::new(left, top),
                size: Vec2::new(width, height),
            },
            color: Vec4::from_array(self.color.map(number)) / 255.0,
        }
    }
}

/// Changes between two keys at the same frame are infinite or not a number. They do not last.
fn number(value: F32) -> f32 {
    Some(value.get()).filter(|value| value.is_finite()).unwrap_or_default()
}

/// Factors are numbered as in Direct3D 9. The screen has no alpha there, which counts as 1.
fn blend(source: u32, screen: u32) -> Result<Blend, Error> {
    const BOTH_INVERSE_SOURCE_ALPHA: u32 = 13;

    if screen == BOTH_INVERSE_SOURCE_ALPHA {
        return Ok(Blend {
            source: Factor::OneMinusSourceAlpha,
            screen: Factor::SourceAlpha,
        });
    }
    let factor = |factor| {
        Ok(match factor {
            1 | 8 => Factor::Zero,
            2 | 7 => Factor::One,
            3 => Factor::SourceColor,
            4 => Factor::OneMinusSourceColor,
            5 => Factor::SourceAlpha,
            6 => Factor::OneMinusSourceAlpha,
            9 => Factor::ScreenColor,
            10 => Factor::OneMinusScreenColor,
            _ => return Err(Error::UnknownBlendFactor(factor)),
        })
    };

    Ok(Blend {
        source: factor(source)?,
        screen: factor(screen)?,
    })
}
