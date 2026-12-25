use std::{io::Cursor, sync::Arc};

use rubato::{Fft, FixedSync, Resampler, audioadapter_buffers::direct::InterleavedSlice};
use symphonia::core::{
    codecs::audio::AudioDecoderOptions,
    errors::Error,
    formats::{FormatOptions, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};

use crate::mixer::Frame;

#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error(transparent)]
    Decoder(#[from] Error),
    #[error(transparent)]
    ResamplerConstruction(#[from] rubato::ResamplerConstructionError),
    #[error(transparent)]
    Resample(#[from] rubato::ResampleError),
    #[error("no audio in the file")]
    Empty,
}

/// Decodes a whole audio file to stereo at `sample_rate`. The content decides the format; charts often have files with a
/// wrong extension.
pub fn decode(file: &Arc<[u8]>, sample_rate: u32) -> Result<Box<[Frame]>, DecodeError> {
    let source = MediaSourceStream::new(Box::new(Cursor::new(file.clone())), Default::default());
    let mut format = symphonia::default::get_probe().probe(&Hint::new(), source, FormatOptions::default(), MetadataOptions::default())?;
    let track = format.default_track(TrackType::Audio).ok_or(DecodeError::Empty)?;
    let track_id = track.id;
    let codec = track.codec_params.as_ref().and_then(|params| params.audio()).ok_or(DecodeError::Empty)?;
    let mut decoder = symphonia::default::get_codecs().make_audio_decoder(codec, &AudioDecoderOptions::default())?;

    let mut frames: Vec<Frame> = Vec::new();
    let mut file_rate = sample_rate;
    let mut packet_samples: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            // A truncated file is played up to the cut.
            Err(Error::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error.into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        let audio = match decoder.decode(&packet) {
            Ok(audio) => audio,
            // Damage is confined to the packet; decoders resume at the next one.
            Err(Error::DecodeError(_)) => continue,
            Err(error) => return Err(error.into()),
        };
        file_rate = audio.spec().rate();
        let channels = audio.spec().channels().count();
        audio.copy_to_vec_interleaved(&mut packet_samples);
        frames.extend(packet_samples.chunks_exact(channels).map(|samples| match samples {
            [mono] => [*mono; 2],
            _ => [samples[0], samples[1]],
        }));
    }
    if frames.is_empty() {
        return Err(DecodeError::Empty);
    }
    if file_rate == sample_rate {
        return Ok(frames.into_boxed_slice());
    }

    let mut resampler = Fft::<f32>::new(file_rate as usize, sample_rate as usize, 1024, 2, FixedSync::Both)?;
    let input = InterleavedSlice::new(frames.as_flattened(), 2, frames.len()).expect("a frame is two samples");
    let resampled = resampler.process_all(&input, frames.len(), None)?.take_data();

    Ok(resampled.as_chunks().0.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_file_becomes_stereo_at_the_output_rate() {
        let samples = [8192_i16; 2205];
        let data_size = size_of_val(&samples) as u32;
        let mut file = Vec::new();
        file.extend(b"RIFF");
        file.extend((36 + data_size).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16_u32.to_le_bytes());
        file.extend([1_u16, 1].into_iter().flat_map(u16::to_le_bytes)); // PCM, one channel
        file.extend([22050_u32, 44100].into_iter().flat_map(u32::to_le_bytes)); // Frames and bytes per second
        file.extend([2_u16, 16].into_iter().flat_map(u16::to_le_bytes)); // Bytes per frame and bits per sample
        file.extend(b"data");
        file.extend(data_size.to_le_bytes());
        file.extend(samples.into_iter().flat_map(i16::to_le_bytes));

        let frames = decode(&file.into(), 48000).unwrap();

        assert_eq!(frames.len(), 4800);
        let [left, right] = frames[2400];
        assert!((left - 0.25).abs() < 0.001, "{left}");
        assert_eq!(left, right);
    }

    #[test]
    fn file_that_is_not_audio_is_an_error() {
        assert!(decode(&Arc::from(*b"not audio"), 48000).is_err());
    }
}
