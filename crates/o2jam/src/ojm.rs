//! The `.ojm` sound container, which comes in two layouts: M30 (Ogg Vorbis only) and OMC/OJM (PCM and Ogg Vorbis).

use std::{
    collections::HashMap,
    mem::{offset_of, size_of},
    sync::Arc,
};

use ryg_chart::SampleId;
use zerocopy::{
    FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned,
    little_endian::{U16, U32},
};

use crate::Error;

pub type Samples = HashMap<SampleId, Arc<[u8]>>;

/// Notes number the key sounds and the background tracks of a container separately.
#[derive(Clone, Copy)]
pub enum Bank {
    Key,
    Background,
}

impl Bank {
    pub fn sample_id(self, index: u16) -> SampleId {
        SampleId((self as u32) << u16::BITS | u32::from(index))
    }
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct M30Header {
    _signature: [u8; 4],
    _version: U32,
    encryption: U32,
    /// Often larger than the actual number of samples.
    _sample_count: U32,
    samples_offset: U32,
    _samples_size: U32,
    _reserved: U32,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct M30Sample {
    _name: [u8; 32],
    size: U32,
    _codec: U16,
    _unknown: U16,
    /// Tells the bank of the sample. The codec usually does too, but not in every file.
    kind: U32,
    index: U16,
    _reserved: U16,
    _pcm_length: U32,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct OmcHeader {
    _signature: [u8; 4],
    /// Either count can be smaller than the actual number of slots.
    _pcm_count: U16,
    _ogg_count: U16,
    pcm_offset: U32,
    ogg_offset: U32,
    _file_size: U32,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct PcmSlot {
    _name: [u8; 32],
    format: PcmFormat,
    _unknown: U32,
    size: U32,
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct OggSlot {
    _name: [u8; 32],
    size: U32,
}

/// Content of a WAV `fmt ` chunk.
#[derive(Clone, Copy, FromBytes, IntoBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct PcmFormat {
    format_tag: U16,
    channels: U16,
    sample_rate: U32,
    byte_rate: U32,
    block_align: U16,
    bits_per_sample: U16,
}

#[derive(IntoBytes, Immutable, Unaligned)]
#[repr(C)]
struct WavHeader {
    riff: [u8; 4],
    riff_size: U32,
    wave: [u8; 4],
    format_id: [u8; 4],
    format_size: U32,
    format: PcmFormat,
    data_id: [u8; 4],
    data_size: U32,
}

/// The samples as audio files.
pub fn load(ojm: &[u8]) -> Result<Samples, Error> {
    match ojm.first_chunk() {
        Some(b"M30\0") => load_m30(ojm),
        Some(b"OMC\0") => load_omc(ojm, Some(PcmCipher::default())),
        Some(b"OJM\0") => load_omc(ojm, None),
        Some(signature) => Err(Error::UnknownContainer(*signature)),
        None => Err(Error::Truncated("OJM")),
    }
}

fn load_m30(ojm: &[u8]) -> Result<Samples, Error> {
    let (header, _) = read::<M30Header>(ojm)?;
    let mask = match header.encryption.get() {
        0 => None,
        16 => Some(b"nami"),
        32 => Some(b"0412"),
        encryption => return Err(Error::UnknownEncryption(encryption)),
    };

    let mut samples = Samples::new();
    let mut rest = ojm.get(header.samples_offset.get() as usize..).ok_or(Error::Truncated("OJM"))?;
    while !rest.is_empty() {
        let (sample, body) = read::<M30Sample>(rest)?;
        let (data, next) = body.split_at_checked(sample.size.get() as usize).ok_or(Error::Truncated("OJM"))?;
        rest = next;

        let bank = match sample.kind.get() {
            1 => Bank::Key,
            0x8000_0000 => Bank::Background,
            kind => return Err(Error::UnknownSampleKind(kind)),
        };
        let mut data = data.to_vec();
        if let Some(mask) = mask {
            // Up to three trailing bytes are left unmasked.
            for word in data.chunks_exact_mut(mask.len()) {
                word.iter_mut().zip(mask).for_each(|(byte, mask)| *byte ^= mask);
            }
        }
        samples.insert(bank.sample_id(sample.index.get()), data.into());
    }

    Ok(samples)
}

fn load_omc(ojm: &[u8], mut cipher: Option<PcmCipher>) -> Result<Samples, Error> {
    let (header, _) = read::<OmcHeader>(ojm)?;
    let ogg_offset = header.ogg_offset.get() as usize;
    let mut pcm = ojm.get(header.pcm_offset.get() as usize..ogg_offset).ok_or(Error::Truncated("OJM"))?;
    let mut ogg = &ojm[ogg_offset..];

    // Samples are numbered by slot, and an empty slot keeps its number.
    let mut samples = Samples::new();
    for index in 0..=u16::MAX {
        if pcm.is_empty() {
            break;
        }
        let (slot, body) = read::<PcmSlot>(pcm)?;
        let (data, next) = body.split_at_checked(slot.size.get() as usize).ok_or(Error::Truncated("OJM"))?;
        pcm = next;
        if data.is_empty() {
            continue;
        }

        let header = WavHeader {
            riff: *b"RIFF",
            riff_size: U32::new((size_of::<WavHeader>() - offset_of!(WavHeader, wave) + data.len()) as u32),
            wave: *b"WAVE",
            format_id: *b"fmt ",
            format_size: U32::new(size_of::<PcmFormat>() as u32),
            format: slot.format,
            data_id: *b"data",
            data_size: slot.size,
        };
        let wav = match &mut cipher {
            Some(cipher) => [header.as_bytes(), &cipher.decrypt(data)].concat(),
            None => [header.as_bytes(), data].concat(),
        };
        samples.insert(Bank::Key.sample_id(index), wav.into());
    }
    for index in 0..=u16::MAX {
        if ogg.is_empty() {
            break;
        }
        let (slot, body) = read::<OggSlot>(ogg)?;
        let (data, next) = body.split_at_checked(slot.size.get() as usize).ok_or(Error::Truncated("OJM"))?;
        ogg = next;
        if !data.is_empty() {
            samples.insert(Bank::Background.sample_id(index), data.into());
        }
    }

    Ok(samples)
}

fn read<T: FromBytes + KnownLayout + Immutable + Unaligned>(bytes: &[u8]) -> Result<(&T, &[u8]), Error> {
    T::ref_from_prefix(bytes).map_err(|_| Error::Truncated("OJM"))
}

/// Obfuscation of PCM data in OMC containers. Its state carries over from one sample to the next.
struct PcmCipher {
    /// The last encrypted byte of the previous group of eight. Each of its bits, from the top, tells whether a byte of the current group is inverted.
    key: u8,
    position: u32,
}

impl Default for PcmCipher {
    fn default() -> Self {
        Self { key: 0xff, position: 0 }
    }
}

impl PcmCipher {
    fn decrypt(&mut self, data: &[u8]) -> Vec<u8> {
        // The bytes left after dividing the data into equal blocks are not moved.
        let mut plain = data.to_vec();
        let block_size = data.len() / BLOCK_COUNT;
        if block_size > 0 {
            for (block, target) in data.chunks_exact(block_size).zip(BLOCK_ORDERS[data.len() % BLOCK_COUNT]) {
                plain[target * block_size..][..block_size].copy_from_slice(block);
            }
        }

        for byte in &mut plain {
            let encrypted = *byte;
            if self.key << self.position & 0x80 != 0 {
                *byte = !encrypted;
            }
            self.position += 1;
            if self.position == u8::BITS {
                self.position = 0;
                self.key = encrypted;
            }
        }

        plain
    }
}

const BLOCK_COUNT: usize = 17;

/// Where each stored block belongs, by the remainder of the data size divided by the block count.
#[rustfmt::skip]
const BLOCK_ORDERS: [[usize; BLOCK_COUNT]; BLOCK_COUNT] = [
    [16, 14, 2, 9, 4, 0, 7, 1, 6, 8, 15, 10, 5, 12, 3, 13, 11],
    [7, 2, 10, 11, 3, 5, 13, 8, 4, 0, 12, 6, 15, 14, 16, 1, 9],
    [12, 13, 3, 0, 6, 9, 10, 1, 7, 8, 16, 2, 11, 14, 4, 15, 5],
    [8, 3, 4, 13, 6, 5, 11, 16, 2, 12, 7, 9, 10, 15, 14, 0, 1],
    [15, 2, 12, 13, 0, 4, 1, 5, 7, 3, 9, 16, 6, 11, 10, 8, 14],
    [0, 4, 11, 16, 15, 13, 12, 6, 5, 7, 1, 2, 3, 8, 9, 10, 14],
    [3, 16, 8, 7, 6, 9, 14, 13, 0, 10, 11, 4, 5, 12, 2, 1, 15],
    [4, 14, 16, 15, 5, 8, 7, 11, 0, 1, 6, 2, 12, 9, 3, 10, 13],
    [6, 13, 14, 7, 16, 10, 11, 0, 1, 12, 15, 2, 3, 8, 9, 4, 5],
    [10, 12, 0, 8, 9, 13, 3, 4, 5, 16, 14, 15, 1, 2, 11, 6, 7],
    [5, 6, 12, 4, 13, 15, 7, 14, 8, 1, 9, 2, 16, 10, 11, 0, 3],
    [11, 15, 4, 14, 3, 1, 0, 2, 13, 12, 6, 7, 5, 16, 9, 8, 10],
    [3, 2, 1, 0, 4, 12, 13, 11, 16, 5, 6, 15, 14, 7, 9, 10, 8],
    [9, 10, 0, 7, 8, 6, 16, 3, 4, 1, 2, 5, 11, 14, 15, 13, 12],
    [10, 6, 9, 12, 11, 16, 7, 8, 0, 15, 3, 1, 2, 5, 13, 14, 4],
    [13, 0, 1, 14, 2, 3, 8, 11, 7, 12, 9, 5, 10, 15, 4, 6, 16],
    [1, 14, 2, 3, 13, 11, 7, 0, 8, 12, 9, 6, 15, 16, 5, 10, 4],
];
