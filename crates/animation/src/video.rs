use std::{ops::Range, sync::Arc};

use filmcraft_mpeg2v::{Decoder, Picture, access_units, probe, scan_access_unit};
use glam::UVec2;
use image::RgbaImage;

use crate::{MAX_IMAGE_SIZE, program_stream};

/// An MPEG-1 or MPEG-2 video, compressed.
pub struct Video {
    stream: Vec<u8>,
    /// Where each picture is in the stream, in the order in which they are decoded.
    pictures: Vec<Range<usize>>,
    /// In pixels.
    size: UVec2,
    /// Per second.
    frame_rate: f64,
}

#[derive(Debug, thiserror::Error)]
pub enum VideoError {
    #[error("not an MPEG video")]
    UnknownFormat,
    #[error("a video of {} by {} pixels cannot be shown", .0.x, .0.y)]
    UnsupportedSize(UVec2),
}

impl Video {
    /// Takes the video out of the contents of a file.
    pub fn open(file: &[u8]) -> Result<Self, VideoError> {
        let stream = program_stream::video(file);
        let pictures = access_units(&stream);
        let first = pictures.first().ok_or(VideoError::UnknownFormat)?;
        let info = probe(&stream[first.clone()]).ok_or(VideoError::UnknownFormat)?;
        let (numerator, denominator) = info.frame_rate.ok_or(VideoError::UnknownFormat)?;
        let size = UVec2::new(info.width, info.height);
        if size.min_element() == 0 || size.max_element() > MAX_IMAGE_SIZE {
            return Err(VideoError::UnsupportedSize(size));
        }

        Ok(Self {
            stream,
            pictures,
            size,
            frame_rate: f64::from(numerator) / f64::from(denominator),
        })
    }

    pub fn size(&self) -> UVec2 {
        self.size
    }

    /// In seconds.
    pub fn duration(&self) -> f64 {
        self.pictures.len() as f64 / self.frame_rate
    }
}

/// Decodes a video while it plays.
pub struct VideoPlayer {
    video: Arc<Video>,
    decoder: Decoder,
    /// How many pictures have gone into the decoder. One more than there are when it has been told of the end.
    fed: usize,
}

impl VideoPlayer {
    pub fn new(video: Arc<Video>) -> Self {
        Self {
            video,
            decoder: Decoder::new(),
            fed: 0,
        }
    }

    /// The picture that is seen `time` seconds after the start, unless it or a later one has been returned before. The first and the last one count as
    /// seen before and after the video.
    pub fn picture_at(&mut self, time: f64) -> Option<RgbaImage> {
        let Video {
            stream,
            pictures,
            size,
            frame_rate,
        } = &*self.video;
        let wanted = ((time.max(0.0) * frame_rate) as usize).min(pictures.len() - 1);

        // Catches up faster from a picture that does not depend on those before it. A few after it may do, and are left out by the decoder.
        if wanted > self.fed + *frame_rate as usize {
            let is_independent = |&index: &usize| scan_access_unit(&stream[pictures[index].clone()]).is_intra();
            if let Some(index) = (self.fed..wanted).rev().find(is_independent) {
                self.decoder.reset();
                self.fed = index;
            }
        }

        // A picture comes out of the decoder when the one after it goes in, since that may have to be decoded, but not seen, before it.
        let mut newest = None;
        while self.fed < wanted + 2 {
            let decoded = match pictures.get(self.fed) {
                Some(range) => self.decoder.decode(&stream[range.clone()], 0).unwrap_or_default(),
                None => self.decoder.flush(),
            };
            newest = decoded.into_iter().next_back().or(newest);
            self.fed += 1;
        }

        newest
            .filter(|picture| UVec2::new(picture.width, picture.height) == *size)
            .map(|picture| to_rgba(&picture))
    }
}

/// Converts the colors as ITU-R BT.601 tells, which videos without other information use.
fn to_rgba(picture: &Picture) -> RgbaImage {
    /// Fractions of the factors have this many bits.
    const PRECISION: u32 = 16;
    let factor = |factor: f64| (factor * f64::from(1 << PRECISION)).round() as i32;
    let [gray, blue_to_blue, blue_to_green, red_to_green, red_to_red] = [255.0 / 219.0, 2.017232, 0.391762, 0.812968, 1.596027].map(factor);
    let color = |value: i32| ((value + (1 << (PRECISION - 1))) >> PRECISION).clamp(0, 255) as u8;

    let (width, chroma_width) = (picture.width as usize, picture.chroma_width() as usize);
    let rows_per_chroma_row = if picture.chroma_height() == picture.height { 1 } else { 2 };
    let mut image = RgbaImage::new(picture.width, picture.height);
    for (y, row) in image.chunks_exact_mut(width * 4).enumerate() {
        let chroma = y / rows_per_chroma_row * chroma_width..;
        let chroma = picture.cb[chroma.clone()].iter().zip(&picture.cr[chroma]);
        for ((pixels, lumas), (&blue, &red)) in row.chunks_mut(8).zip(picture.y[y * width..][..width].chunks(2)).zip(chroma) {
            let (blue, red) = (i32::from(blue) - 128, i32::from(red) - 128);
            for (pixel, &luma) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(lumas) {
                let luma = (i32::from(luma) - 16) * gray;
                *pixel = [
                    color(luma + red * red_to_red),
                    color(luma - blue * blue_to_green - red * red_to_green),
                    color(luma + blue * blue_to_blue),
                    255,
                ];
            }
        }
    }

    image
}
