//! DJMax Trilogy songs: `.pak` archives holding the patterns of a song and the sounds they play.

mod chart;
mod keys;
mod pak;
mod pattern;

use std::{
    borrow::Cow,
    io::{self, ErrorKind},
};

use ryg_chart::Chart;

use crate::pak::Pak;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{USB_KEY_FILE} is missing: put this 128-byte dump of the game's USB key next to the paks, which cannot be decrypted without it")]
    MissingUsbKey,
    #[error("{USB_KEY_FILE} has {0} bytes instead of 128: the paks can only be decrypted with a complete dump of the game's USB key")]
    InvalidUsbKey(usize),
    #[error("cannot read {name}")]
    Read { name: String, source: io::Error },
    #[error("not a DJMax Trilogy pak")]
    NotPak,
    #[error("unexpected end of the pak")]
    TruncatedPak,
    #[error("cannot read the pak entry at {0:#x}; the pak is damaged or the dump of the USB key is wrong")]
    UnreadableEntry(usize),
    #[error("cannot unpack {name}")]
    Unpack { name: String, source: lzokay_native::Error },
    #[error("checksum mismatch in {0}")]
    Checksum(String),
    #[error("a pattern plays {0}, which is not in the pak")]
    MissingSound(String),
    #[error("not a pattern file")]
    NotPattern,
    #[error("unexpected end of the pattern")]
    TruncatedPattern,
    #[error("unknown pattern version {0:#x}")]
    UnknownVersion(u16),
    #[error("unknown pattern event {0}")]
    UnknownEvent(u8),
    #[error("a pattern of {ticks} ticks cannot be divided into measures of {ticks_per_measure}")]
    InvalidLength { ticks: u32, ticks_per_measure: u16 },
    #[error("invalid tempo {0}")]
    InvalidTempo(f32),
}

/// Named after the place of the data in the dongle: file 16128, from byte 10 on.
const USB_KEY_FILE: &str = "USB_16128_10.dat";

/// Loads the patterns of a song, by key mode and then from easy to hard. `pak` is the content of `file_name`, either the base pak of the song or
/// one of its patches. `read_file` returns a file next to it by name, without regard to case: the other paks of the song and the dump of the USB
/// key that comes with the game, with which entry names and sizes are masked.
pub fn load(file_name: &str, pak: &[u8], read_file: &dyn Fn(&str) -> io::Result<Vec<u8>>) -> Result<Vec<Chart>, Error> {
    let usb_key = read_file(USB_KEY_FILE).map_err(|source| match source.kind() {
        ErrorKind::NotFound => Error::MissingUsbKey,
        _ => Error::Read {
            name: USB_KEY_FILE.to_owned(),
            source,
        },
    })?;
    let usb_key = usb_key.as_slice().try_into().map_err(|_| Error::InvalidUsbKey(usb_key.len()))?;

    let files = read_paks(file_name, pak, read_file)?;
    let mut pak = Pak::default();
    for file in &files {
        pak.add(file, usb_key)?;
    }

    chart::load(&pak)
}

/// The base pak `<song>.pak` and its patches `<song>_0001.pak`, `<song>_0002.pak` and so on, in the order in which they replace each other's files.
fn read_paks<'a>(file_name: &str, pak: &'a [u8], read_file: &dyn Fn(&str) -> io::Result<Vec<u8>>) -> Result<Vec<Cow<'a, [u8]>>, Error> {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(stem, _)| stem);
    let song = match stem.rsplit_once('_') {
        Some((song, number)) if number.len() == 4 && number.bytes().all(|byte| byte.is_ascii_digit()) => song,
        _ => stem,
    };

    let mut files = Vec::new();
    for patch in 0..=9999 {
        let name = match patch {
            0 => format!("{song}.pak"),
            _ => format!("{song}_{patch:04}.pak"),
        };
        if name.eq_ignore_ascii_case(file_name) {
            files.push(Cow::Borrowed(pak));
            continue;
        }
        match read_file(&name) {
            Ok(file) => files.push(Cow::Owned(file)),
            Err(error) if patch > 0 && error.kind() == ErrorKind::NotFound => break,
            Err(source) => return Err(Error::Read { name, source }),
        }
    }

    Ok(files)
}
