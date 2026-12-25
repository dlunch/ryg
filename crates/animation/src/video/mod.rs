mod bink;
mod mpeg;
mod program_stream;

use std::sync::Arc;

use glam::UVec2;
use image::RgbaImage;

use crate::MAX_IMAGE_SIZE;

/// An MPEG-1, MPEG-2 or Bink 1 video, compressed. Its sound is ignored.
#[derive(Clone)]
pub struct Video {
    stream: Stream,
    info: VideoInfo,
}

#[derive(Clone)]
enum Stream {
    Mpeg(Arc<mpeg::Stream>),
    Bink(Arc<[u8]>),
}

#[derive(Clone)]
struct VideoInfo {
    /// In pixels.
    size: UVec2,
    /// Per second, as a fraction.
    frame_rate: (u32, u32),
    picture_count: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum VideoError {
    #[error("not an MPEG or Bink video")]
    UnknownFormat,
    #[error("Bink video: {0}")]
    Bink(String),
    #[error("a video of {} by {} pixels cannot be shown", .0.x, .0.y)]
    UnsupportedSize(UVec2),
    #[error("a video of {picture_count} pictures, {} / {} per second, cannot be shown", frame_rate.0, frame_rate.1)]
    InvalidLength { picture_count: usize, frame_rate: (u32, u32) },
}

impl Video {
    /// Detects the format from the contents of the file.
    pub fn open(file: Arc<[u8]>) -> Result<Self, VideoError> {
        if file.starts_with(b"BIK") {
            let info = bink::probe(&file)?;
            return Ok(Self {
                stream: Stream::Bink(file),
                info,
            });
        }

        let (stream, info) = mpeg::Stream::open(&file)?;
        Ok(Self {
            stream: Stream::Mpeg(stream.into()),
            info,
        })
    }

    /// What `open` makes the same video of.
    pub fn contents(&self) -> &[u8] {
        match &self.stream {
            Stream::Mpeg(stream) => stream.contents(),
            Stream::Bink(file) => file,
        }
    }

    pub fn size(&self) -> UVec2 {
        self.info.size
    }

    /// In seconds.
    pub fn duration(&self) -> f64 {
        self.info.picture_count as f64 / self.info.frame_rate()
    }
}

impl VideoInfo {
    fn new(size: UVec2, frame_rate: (u32, u32), picture_count: usize) -> Result<Self, VideoError> {
        if size.min_element() == 0 || size.max_element() > MAX_IMAGE_SIZE {
            return Err(VideoError::UnsupportedSize(size));
        }
        if picture_count == 0 || frame_rate.0 == 0 || frame_rate.1 == 0 {
            return Err(VideoError::InvalidLength { picture_count, frame_rate });
        }

        Ok(Self {
            size,
            frame_rate,
            picture_count,
        })
    }

    fn frame_rate(&self) -> f64 {
        f64::from(self.frame_rate.0) / f64::from(self.frame_rate.1)
    }
}

/// Decodes a video while it plays.
pub struct VideoPlayer {
    info: VideoInfo,
    decoder: Decoder,
}

enum Decoder {
    Mpeg(Box<mpeg::Decoder>),
    Bink(Box<bink::Decoder>),
}

impl VideoPlayer {
    pub fn new(video: &Video) -> Self {
        Self {
            info: video.info.clone(),
            decoder: match &video.stream {
                Stream::Mpeg(stream) => Decoder::Mpeg(mpeg::Decoder::new(stream.clone()).into()),
                Stream::Bink(file) => Decoder::Bink(bink::Decoder::new(file.clone()).into()),
            },
        }
    }

    /// The picture that is seen `time` seconds after the start, unless it or a later one has been returned before. The first and the last picture
    /// count as seen before and after the video.
    pub fn picture_at(&mut self, time: f64) -> Option<RgbaImage> {
        let wanted = ((time.max(0.0) * self.info.frame_rate()) as usize).min(self.info.picture_count - 1);
        let picture = match &mut self.decoder {
            Decoder::Mpeg(decoder) => decoder.advance_to(wanted),
            Decoder::Bink(decoder) => decoder.advance_to(wanted),
        };

        // An MPEG video may change its size, which its place on the stage does not.
        picture.filter(|picture| UVec2::from(picture.dimensions()) == self.info.size)
    }
}
