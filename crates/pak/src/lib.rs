//! The XIP3 archives of DJMax Trilogy, `.pak` files. Their directory entries are masked, and the first bytes of each file are encrypted with RSA over
//! 55-bit moduli.

mod keys;

use std::{
    io::{self, Cursor, ErrorKind, Read, Seek, SeekFrom},
    iter,
    mem::size_of,
    ops::Range,
    sync::Arc,
};

use encoding_rs::EUC_KR;
use ryg_vfs::{File, FilePath, ReadError, Vfs};

use zerocopy::{
    FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned,
    little_endian::{U32, U64},
};

use crate::keys::{EXPONENTS, HEADER_MASK, MODULI, USB_KEY};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read the pak")]
    Read(#[source] io::Error),
    #[error("not a DJMax Trilogy pak")]
    NotPak,
    #[error("unexpected end of the pak")]
    Truncated,
    #[error("cannot read the pak entry at {0:#x}")]
    UnreadableEntry(u64),
    #[error("cannot unpack the entry: {0}")]
    Unpack(lzokay_native::Error),
    #[error("checksum mismatch")]
    Checksum,
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            ErrorKind::UnexpectedEof => Self::Truncated,
            _ => Self::Read(error),
        }
    }
}

/// Which key decrypts the first block of the directory; for a file it depends on its position.
const DIRECTORY_KEY: u8 = 12;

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
    fn offset(&self) -> u32 {
        let [a, _, b, _, c, _, _, d] = self.0;
        u32::from_le_bytes([a, b, c, d])
    }

    fn size(&self) -> u16 {
        let [_, _, _, high, _, low, _, _] = self.0;
        u16::from_le_bytes([low, high])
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
    /// Selects the byte of `USB_KEY` by its masked value.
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

/// Puts the files in the archive with contents `pak` into `files`. They are unpacked when they are read.
pub fn mount(files: &mut Vfs, pak: &Arc<[u8]>) -> Result<(), Error> {
    walk(&mut Cursor::new(&**pak), |_, path, header| {
        let start = header.data_offset.get() as usize;
        let size = header.packed_size.get() as usize;
        if pak[start..].len() < size {
            return Err(Error::Truncated);
        }
        files.insert(path, Entry::new(&header, pak.clone(), start..start + size));

        Ok(())
    })
}

/// Like `mount`, but only of the files that `is_needed`, and without reading more than the headers of the others.
pub fn mount_partly(files: &mut Vfs, pak: &mut (impl Read + Seek), is_needed: impl Fn(&FilePath) -> bool) -> Result<(), Error> {
    walk(pak, |pak, path, header| {
        if !is_needed(&path) {
            return Ok(());
        }
        // The size is not to be trusted with an allocation before the data is there.
        let mut data = Vec::new();
        let size = header.packed_size.get();
        if pak.take(size.into()).read_to_end(&mut data)? != size as usize {
            return Err(Error::Truncated);
        }
        files.insert(path, Entry::new(&header, data.into(), 0..size as usize));

        Ok(())
    })
}

/// Passes the header of each entry to `visit` with the path of its file, while `pak` is at the start of its data.
fn walk<R: Read + Seek>(pak: &mut R, mut visit: impl FnMut(&mut R, FilePath, EntryHeader) -> Result<(), Error>) -> Result<(), Error> {
    let header = Header::read_from_io(&mut *pak)?;
    if header.signature != *b"XIP3" {
        return Err(Error::NotPak);
    }
    let directory_offset = u64::from(header.directory.offset());
    let mut directory = vec![0; header.directory.size().into()];
    pak.seek(SeekFrom::Start(directory_offset))?;
    pak.read_exact(&mut directory)?;
    let (directory, _) = Directory::read_from_prefix(&decrypt(&directory, DIRECTORY_KEY)).map_err(|_| Error::Truncated)?;

    let mut offset = u64::from(directory.first_entry.get());
    for remaining in (1..=directory.entry_count.get()).rev() {
        if offset == directory_offset {
            offset += u64::from(header.directory.size());
        }
        pak.seek(SeekFrom::Start(offset))?;
        let mut header = EntryHeader::read_from_io(&mut *pak)?;
        header.unmask(remaining as u8);

        let data_offset = offset + size_of::<EntryHeader>() as u64;
        if u64::from(header.data_offset.get()) != data_offset {
            return Err(Error::UnreadableEntry(offset));
        }
        offset = data_offset + u64::from(header.packed_size.get());

        let name = header.name.split(|byte| *byte == 0).next().unwrap_or_default();
        let (path, _) = EUC_KR.decode_without_bom_handling(name);
        visit(pak, FilePath::from(&*path), header)?;
    }

    Ok(())
}

impl EntryHeader {
    fn unmask(&mut self, first_mask: u8) {
        let usb_mask = USB_KEY[(self.id.get() % USB_KEY.len() as u64) as usize];
        let masks = iter::successors(Some(first_mask), |index| Some(index.wrapping_add(size_of::<U32>() as u8)));
        for (byte, mask) in iter::zip(self.as_mut_bytes().iter_mut().step_by(size_of::<U32>()), masks) {
            *byte ^= usb_mask ^ HEADER_MASK[usize::from(mask)];
        }
    }
}

struct Entry {
    size: usize,
    crc32: u32,
    key: u8,
    /// Has the packed data in `range`.
    pak: Arc<[u8]>,
    range: Range<usize>,
}

impl Entry {
    fn new(header: &EntryHeader, pak: Arc<[u8]>, range: Range<usize>) -> Self {
        Self {
            size: header.size.get() as usize,
            crc32: header.crc32.get(),
            key: header.data_offset.get() as u8,
            pak,
            range,
        }
    }
}

impl File for Entry {
    fn read(&self) -> Result<Arc<[u8]>, ReadError> {
        let (sizes, body) = ShuffledSizes::ref_from_prefix(&self.pak[self.range.clone()]).map_err(|_| Error::Truncated)?;
        let (encrypted, rest) = body.split_at_checked(sizes.encrypted()).ok_or(Error::Truncated)?;
        let mut compressed = decrypt(encrypted, self.key);
        compressed.truncate(sizes.decrypted());
        compressed.extend(rest);

        let content = lzokay_native::decompress_all_bounded(&compressed, self.size).map_err(Error::Unpack)?;
        if crc32fast::hash(&content) != self.crc32 {
            return Err(Error::Checksum.into());
        }

        Ok(content.into())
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
