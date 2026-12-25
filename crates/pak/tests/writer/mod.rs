//! Writes paks.

#[expect(dead_code)]
#[path = "../../src/keys.rs"]
mod keys;

use encoding_rs::EUC_KR;
use keys::{HEADER_MASK, MODULI, USB_KEY};

const FIRST_KEY: usize = 12;
/// Undo the exponents of the keys from `FIRST_KEY` on.
const INVERSE_EXPONENTS: [u64; 3] = [6707115854142817, 1676789355366145, 6707300202228169];

/// Data that starts at a position with this remainder is encrypted with the keys from `FIRST_KEY` on.
pub const FIRST_ENTRY: usize = 256 + FIRST_KEY - ENTRY_HEADER_SIZE;
pub const ENTRY_HEADER_SIZE: usize = 156;

fn encrypt(plain: &[u8; 12]) -> Vec<u8> {
    let mut words = Vec::new();
    for (index, word) in plain.as_chunks().0.iter().enumerate() {
        let modulus = u128::from(MODULI[FIRST_KEY + index]);
        let mut block = 1;
        for bit in (0..u64::BITS).rev() {
            block = block * block % modulus;
            if INVERSE_EXPONENTS[index] >> bit & 1 != 0 {
                block = block * u128::from(u32::from_le_bytes(*word)) % modulus;
            }
        }
        words.extend([block as u32, (block >> 32) as u32]);
    }
    words[0] ^= 24 ^ 0x9898_9898;
    words[4] ^= words[0];
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

/// Content as an LZO1X stream of one literal run, which has to be longer than 18 bytes.
fn compress(content: &[u8]) -> Vec<u8> {
    let length = content.len() - 19;
    let run = [vec![0; 1 + length / 255], vec![(length % 255) as u8 + 1]].concat();
    [&run, content, &[0x11, 0, 0]].concat()
}

/// A pak with files by path.
pub fn pak(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut file = vec![0; FIRST_ENTRY];
    for (index, (path, content)) in entries.iter().enumerate() {
        let data_offset = file.len() + ENTRY_HEADER_SIZE;
        let compressed = compress(content);
        let data = if data_offset % 256 == FIRST_KEY {
            let (head, rest) = compressed.split_first_chunk().unwrap();
            [&[0, 24, 0, 0, 0, 0, 12, 0], encrypt(head).as_slice(), rest].concat()
        } else {
            [&[0; 8], compressed.as_slice()].concat()
        };

        let mut header = [0; ENTRY_HEADER_SIZE];
        header[..4].copy_from_slice(&(data.len() as u32).to_le_bytes());
        header[4..8].copy_from_slice(&(content.len() as u32).to_le_bytes());
        let (path, ..) = EUC_KR.encode(path);
        header[16..][..path.len()].copy_from_slice(&path);
        header[144..148].copy_from_slice(&crc32fast::hash(content).to_le_bytes());
        header[152..].copy_from_slice(&(data_offset as u32).to_le_bytes());
        let first_mask = entries.len() - index;
        let id = 1000 + index as u64;
        let usb_mask = USB_KEY[id as usize % USB_KEY.len()];
        for (dword, byte) in header.iter_mut().step_by(4).enumerate() {
            *byte ^= usb_mask ^ HEADER_MASK[(first_mask + dword * 4) % 256];
        }
        // The byte of the USB key is selected by the id as stored.
        header[8..16].copy_from_slice(&id.to_le_bytes());
        file.extend(header);
        file.extend(data);
    }

    let [a, b, c, d] = (file.len() as u32).to_le_bytes();
    file[..12].copy_from_slice(&[b'X', b'I', b'P', b'3', a, 0, b, 0, c, 24, 0, d]);
    let mut directory = [0; 12];
    directory[2..6].copy_from_slice(&(FIRST_ENTRY as u32).to_le_bytes());
    directory[6..10].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    file.extend(encrypt(&directory));
    file
}
