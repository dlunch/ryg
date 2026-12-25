use std::{ops::Range, sync::Arc};

use filmcraft_mpeg2v::{Picture, access_units, probe, scan_access_unit};
use glam::UVec2;
use image::RgbaImage;

use super::{VideoError, VideoInfo, program_stream};

pub struct Stream {
    data: Vec<u8>,
    /// Where each picture is in the data, in the order in which they are decoded.
    pictures: Vec<Range<usize>>,
}

impl Stream {
    /// Takes the video out of the contents of a file.
    pub fn open(file: &[u8]) -> Result<(Self, VideoInfo), VideoError> {
        let data = program_stream::video(file);
        let pictures = access_units(&data);
        let first = pictures.first().ok_or(VideoError::UnknownFormat)?;
        let sequence = probe(&data[first.clone()]).ok_or(VideoError::UnknownFormat)?;
        let frame_rate = sequence.frame_rate.ok_or(VideoError::UnknownFormat)?;
        let info = VideoInfo::new(UVec2::new(sequence.width, sequence.height), frame_rate, pictures.len())?;

        Ok((Self { data, pictures }, info))
    }

    /// The video without anything else that was in the file.
    pub fn contents(&self) -> &[u8] {
        &self.data
    }
}

pub struct Decoder {
    stream: Arc<Stream>,
    decoder: filmcraft_mpeg2v::Decoder,
    /// How many pictures have gone into the decoder. One more than there are when it has been told of the end.
    fed: usize,
}

impl Decoder {
    pub fn new(stream: Arc<Stream>) -> Self {
        Self {
            stream,
            decoder: filmcraft_mpeg2v::Decoder::new(),
            fed: 0,
        }
    }

    /// See `VideoPlayer::picture_at`.
    pub fn advance_to(&mut self, wanted: usize) -> Option<RgbaImage> {
        /// How many pictures behind it is worth to look for another way to catch up.
        const LONG_WAY: usize = 30;

        let Stream { data, pictures } = &*self.stream;
        // There may be a picture that does not depend on those before it. A few after it may do, and are left out by the decoder.
        if wanted > self.fed + LONG_WAY {
            let is_independent = |&index: &usize| scan_access_unit(&data[pictures[index].clone()]).is_intra();
            if let Some(index) = (self.fed..wanted).rev().find(is_independent) {
                self.decoder.reset();
                self.fed = index;
            }
        }

        // A picture comes out of the decoder when the one after it goes in, since that may have to be decoded, but not seen, before it.
        let mut newest = None;
        while self.fed < wanted + 2 {
            let decoded = match pictures.get(self.fed) {
                Some(range) => self.decoder.decode(&data[range.clone()], 0).unwrap_or_default(),
                None => self.decoder.flush(),
            };
            newest = decoded.into_iter().next_back().or(newest);
            self.fed += 1;
        }

        newest.map(|picture| to_rgba(&picture))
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
