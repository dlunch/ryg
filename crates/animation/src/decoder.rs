use std::{collections::BTreeSet, io::Cursor, sync::Arc};

use image::{DynamicImage, ImageReader, ImageResult, Limits, RgbaImage};
use tracing::warn;

use crate::{Animation, ImageFile, ImageId, MAX_IMAGE_SIZE};

/// Seconds from when an image is decoded until it is seen.
const LEAD: f64 = 2.0;

/// Decodes the images of an animation shortly before they are seen.
pub struct Decoder {
    animation: Arc<Animation>,
    /// Those whose last change was not to be dropped.
    kept: BTreeSet<ImageId>,
    /// Those that cannot be decoded.
    broken: BTreeSet<ImageId>,
}

pub enum Change {
    Show(RgbaImage),
    /// It is not needed for now.
    Drop,
}

impl Decoder {
    pub fn new(animation: Arc<Animation>) -> Self {
        Self {
            animation,
            kept: BTreeSet::new(),
            broken: BTreeSet::new(),
        }
    }

    /// The next change to the images that are kept to draw the animation from `time` on, or `None` if they are all there. Decodes one image at most.
    pub fn next_change(&mut self, time: f64) -> Option<(ImageId, Change)> {
        let needed = self.animation.images_between(time, time + LEAD);
        if let Some(&id) = self.kept.iter().find(|id| !needed.contains(id)) {
            self.kept.remove(&id);
            return Some((id, Change::Drop));
        }

        for id in needed {
            if self.broken.contains(&id) || self.kept.contains(&id) {
                continue;
            }
            match self.animation.images[id.0].decode() {
                Ok(image) => {
                    self.kept.insert(id);
                    return Some((id, Change::Show(image)));
                }
                Err(error) => {
                    warn!("a picture of an animation is left out: {error}");
                    self.broken.insert(id);
                }
            }
        }

        None
    }
}

impl ImageFile {
    fn decode(&self) -> ImageResult<RgbaImage> {
        let mut image = decode_image(&self.contents)?.into_rgba8();
        if self.is_black_transparent {
            for pixel in image.pixels_mut().filter(|pixel| pixel.0[..3] == [0; 3]) {
                pixel.0[3] = 0;
            }
        }

        Ok(image)
    }
}

/// Decodes a bmp, jpg or png file. Detects the format from the contents, as the names of files are not reliable.
pub fn decode_image(data: &[u8]) -> ImageResult<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIZE);
    limits.max_image_height = Some(MAX_IMAGE_SIZE);
    reader.limits(limits);

    reader.decode()
}
