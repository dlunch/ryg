//! The XIP3 archive. Its directory entries are masked, and the first bytes of each file are encrypted with RSA over 55-bit moduli.

use std::{collections::BTreeMap, iter, mem::size_of};

use zerocopy::{
    FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned,
    little_endian::{U32, U64},
};

use crate::{
    Error,
    keys::{EXPONENTS, HEADER_MASK, MODULI},
};

/// Which key decrypts the first block of the directory; for a file it depends on its position.
const DIRECTORY_KEY: u8 = 12;
/// The rest of the USB key is not used.
const USED_USB_KEY: u64 = 125;

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Header {
    signature: [u8; 4],
    directory: ShuffledRange,
}

/// Position and size of the directory with their bytes out of order.
#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(transparent)]
struct ShuffledRange([u8; 8]);

impl ShuffledRange {
    fn offset(&self) -> usize {
        let [a, _, b, _, c, _, _, d] = self.0;
        u32::from_le_bytes([a, b, c, d]) as usize
    }

    fn size(&self) -> usize {
        let [_, _, _, high, _, low, _, _] = self.0;
        u16::from_le_bytes([low, high]).into()
    }
}

#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Directory {
    _unknown: [u8; 2],
    first_entry: U32,
    entry_count: U32,
    _compressed: u8,
    _check: u8,
}

/// Precedes the data of each entry.
#[derive(FromBytes, IntoBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct EntryHeader {
    packed_size: U32,
    size: U32,
    /// Selects the byte of the USB key by its masked value.
    id: U64,
    name: [u8; 128],
    crc32: U32,
    _byte_sum: U32,
    data_offset: U32,
}

/// Sizes of the encrypted part of an entry, before and after decryption, with their bytes out of order.
#[derive(FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(transparent)]
struct ShuffledSizes([u8; 8]);

impl ShuffledSizes {
    fn encrypted(&self) -> usize {
        let [c, a, _, b, _, d, _, _] = self.0;
        u32::from_le_bytes([a, b, c, d]) as usize
    }

    fn decrypted(&self) -> usize {
        let [_, _, d, _, b, _, a, c] = self.0;
        u32::from_le_bytes([a, b, c, d]) as usize
    }
}

/// The files of a song, gathered from its archives.
#[derive(Default)]
pub struct Pak<'a> {
    /// By lower-case path, as the game does not distinguish case.
    entries: BTreeMap<Vec<u8>, Entry<'a>>,
}

pub struct Entry<'a> {
    pub path: Vec<u8>,
    size: usize,
    crc32: u32,
    key: u8,
    data: &'a [u8],
}

impl<'a> Pak<'a> {
    /// Adds the entries of an archive, replacing those with the same path.
    pub fn add(&mut self, file: &'a [u8], usb_key: &[u8; 128]) -> Result<(), Error> {
        let (header, _) = Header::ref_from_prefix(file).map_err(|_| Error::NotPak)?;
        if header.signature != *b"XIP3" {
            return Err(Error::NotPak);
        }
        let directory_offset = header.directory.offset();
        let directory_size = header.directory.size();
        let directory = file
            .get(directory_offset..)
            .and_then(|rest| rest.get(..directory_size))
            .ok_or(Error::TruncatedPak)?;
        let (directory, _) = Directory::read_from_prefix(&decrypt(directory, DIRECTORY_KEY)).map_err(|_| Error::TruncatedPak)?;

        let mut offset = directory.first_entry.get() as usize;
        for remaining in (1..=directory.entry_count.get()).rev() {
            if offset == directory_offset {
                offset += directory_size;
            }
            let rest = file.get(offset..).ok_or(Error::TruncatedPak)?;
            let (mut header, body) = EntryHeader::read_from_prefix(rest).map_err(|_| Error::TruncatedPak)?;
            header.unmask(remaining as u8, usb_key);

            let data_offset = offset + size_of::<EntryHeader>();
            if header.data_offset.get() as usize != data_offset {
                return Err(Error::UnreadableEntry(offset));
            }
            let data = body.get(..header.packed_size.get() as usize).ok_or(Error::TruncatedPak)?;
            let path = header.name.split(|byte| *byte == 0).next().unwrap_or_default().to_vec();
            self.entries.insert(
                path.to_ascii_lowercase(),
                Entry {
                    path,
                    size: header.size.get() as usize,
                    crc32: header.crc32.get(),
                    key: data_offset as u8,
                    data,
                },
            );
            offset = data_offset + data.len();
        }

        Ok(())
    }

    pub fn entries(&self) -> impl Iterator<Item = (&[u8], &Entry<'a>)> {
        self.entries.iter().map(|(path, entry)| (path.as_slice(), entry))
    }

    pub fn entry(&self, lowercase_path: &[u8]) -> Option<&Entry<'a>> {
        self.entries.get(lowercase_path)
    }
}

impl EntryHeader {
    fn unmask(&mut self, first_mask: u8, usb_key: &[u8; 128]) {
        let usb_mask = usb_key[(self.id.get() % USED_USB_KEY) as usize];
        let masks = iter::successors(Some(first_mask), |index| Some(index.wrapping_add(size_of::<U32>() as u8)));
        for (byte, mask) in iter::zip(self.as_mut_bytes().iter_mut().step_by(size_of::<U32>()), masks) {
            *byte ^= usb_mask ^ HEADER_MASK[usize::from(mask)];
        }
    }
}

impl Entry<'_> {
    pub fn read(&self) -> Result<Vec<u8>, Error> {
        let (sizes, body) = ShuffledSizes::ref_from_prefix(self.data).map_err(|_| Error::TruncatedPak)?;
        let (encrypted, rest) = body.split_at_checked(sizes.encrypted()).ok_or(Error::TruncatedPak)?;
        let mut compressed = decrypt(encrypted, self.key);
        compressed.truncate(sizes.decrypted());
        compressed.extend(rest);

        let name = || String::from_utf8_lossy(&self.path).into_owned();
        let content = lzokay_native::decompress_all_bounded(&compressed, self.size).map_err(|source| Error::Unpack { name: name(), source })?;
        if crc32fast::hash(&content) != self.crc32 {
            return Err(Error::Checksum(name()));
        }

        Ok(content)
    }
}

/// Each eight-byte block decrypts to four bytes, with the key following that of the previous block.
fn decrypt(data: &[u8], first_key: u8) -> Vec<u8> {
    let mut words: Vec<_> = data.as_chunks().0.iter().map(|word| u32::from_le_bytes(*word)).collect();
    if let Some(&mask) = words.first() {
        words[0] ^= data.len() as u32 ^ 0x9898_9898;
        let masked = words.len().saturating_sub(2).div_ceil(4);
        words.iter_mut().skip(4).take(masked).for_each(|word| *word ^= mask);
    }

    let keys = iter::successors(Some(first_key), |key| Some(key.wrapping_add(1))).map(usize::from);
    iter::zip(words.as_chunks().0, keys)
        .flat_map(|([low, high], key)| {
            let block = u64::from(*low) | u64::from(*high) << u32::BITS;
            (pow_mod(block, EXPONENTS[key], MODULI[key]) as u32).to_le_bytes()
        })
        .collect()
}

fn pow_mod(base: u64, mut exponent: u64, modulus: u64) -> u64 {
    let multiply = |a, b| (u128::from(a) * u128::from(b) % u128::from(modulus)) as u64;
    let mut square = base;
    let mut power = 1;
    while exponent > 0 {
        if exponent & 1 != 0 {
            power = multiply(power, square);
        }
        square = multiply(square, square);
        exponent >>= 1;
    }

    power
}
