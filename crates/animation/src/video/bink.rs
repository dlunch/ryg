use std::sync::Arc;

use glam::UVec2;
use image::RgbaImage;
use mercs2_bink::{Movie, VideoDecoder, rgb};
use tracing::warn;

use super::{VideoError, VideoInfo};

/// How many pictures are decoded at once at most, for the frames of the browser to stay short. Each depends on the one before it, so none can be
/// passed over to catch up.
const CATCH_UP_LIMIT: usize = 4;

/// Describes the video in `file`, which a `Decoder` can decode then.
pub fn probe(file: &[u8]) -> Result<VideoInfo, VideoError> {
    let movie = Movie::parse(file).map_err(VideoError::Bink)?;
    let info = VideoInfo::new(UVec2::new(movie.width, movie.height), movie.fps, movie.frame_count as usize)?;
    VideoDecoder::new(&movie).map_err(VideoError::Bink)?;

    Ok(info)
}

pub struct Decoder {
    file: Arc<[u8]>,
    decoder: VideoDecoder,
    decoded: usize,
}

impl Decoder {
    /// Takes a file that `probe` has accepted.
    pub fn new(file: Arc<[u8]>) -> Self {
        let decoder = Movie::parse(&file).and_then(|movie| VideoDecoder::new(&movie));

        Self {
            decoder: decoder.expect("the file has been accepted"),
            file,
            decoded: 0,
        }
    }

    /// See `VideoPlayer::picture_at`.
    pub fn advance_to(&mut self, wanted: usize) -> Option<RgbaImage> {
        if self.decoded > wanted {
            return None;
        }

        let movie = Movie::parse(&self.file).expect("the file has been accepted");
        let last = wanted.min(self.decoded + CATCH_UP_LIMIT - 1);
        while self.decoded <= last {
            let index = self.decoded;
            self.decoded += 1;
            match self.decoder.decode(&movie, index as u32) {
                Ok(frame) if index == last => return RgbaImage::from_raw(frame.width, frame.height, rgb::to_rgba(frame)),
                Ok(_) => {}
                Err(error) => {
                    warn!("a video stops: {error}");
                    self.decoded = movie.frame_count as usize;
                }
            }
        }

        None
    }
}
