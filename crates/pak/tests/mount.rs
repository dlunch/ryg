use std::{
    io::{Cursor, Read, Seek, SeekFrom},
    sync::Arc,
};

use ryg_pak::{Error, mount, mount_partly};
use ryg_vfs::{FilePath, Vfs};

mod writer;

use writer::{ENTRY_HEADER_SIZE, FIRST_ENTRY, pak};

const FIRST: &[u8] = b"contents of the first file";
const SECOND: &[u8] = b"contents of the second file";

/// The path as spelled in the pak, and the contents.
fn contents(files: &Vfs) -> Vec<(&str, Arc<[u8]>)> {
    files.paths().map(|path| (path.as_str(), files.read(path).unwrap())).collect()
}

#[test]
fn files_of_paks_become_files_like_others() {
    let mut files = Vfs::default();
    files.insert("song/loose.txt".into(), Arc::<[u8]>::from(FIRST));
    mount(
        &mut files,
        &pak(&[("Song\\A.txt", FIRST), ("Song\\b.txt", FIRST), ("Song\\밴드.txt", SECOND)]).into(),
    )
    .unwrap();
    mount(&mut files, &pak(&[("Song\\B.txt", SECOND)]).into()).unwrap();

    let expected = [
        ("Song/A.txt", FIRST),
        ("Song/B.txt", SECOND),
        ("song/loose.txt", FIRST),
        ("Song/밴드.txt", SECOND),
    ];
    assert_eq!(contents(&files), expected.map(|(path, content)| (path, content.into())));
}

/// Counts the bytes that are read.
struct Counted<'a>(Cursor<&'a [u8]>, usize);

impl Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.0.read(buffer)?;
        self.1 += count;
        Ok(count)
    }
}

impl Seek for Counted<'_> {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(position)
    }
}

#[test]
fn reads_only_what_is_needed_of_a_pak() {
    let long = vec![0; 100_000];
    let pak = pak(&[("Song\\sound.ogg", &long), ("Song\\Chart.pt", FIRST), ("Song\\other.ogg", &long)]);
    let mut pak = Counted(Cursor::new(&pak), 0);
    let mut files = Vfs::default();
    mount_partly(&mut files, &mut pak, |path| path.extension() == "pt").unwrap();

    assert_eq!(contents(&files), [("Song/Chart.pt", FIRST.into())]);
    assert!(pak.1 < 1000, "{}", pak.1);
}

#[test]
fn reports_unreadable_paks() {
    let read = |pak: &[u8]| {
        let mut files = Vfs::default();
        mount(&mut files, &pak.into())?;
        let error = files.read(&FilePath::from("a.txt")).map(drop).unwrap_err();
        let ryg_vfs::Error::Unreadable { reason, .. } = error else {
            panic!("{error}")
        };
        Err::<(), _>(*reason.downcast::<Error>().unwrap())
    };
    let pak = pak(&[("a.txt", FIRST)]);
    assert!(matches!(read(b"PK\x03\x04 not a song pak"), Err(Error::NotPak)));
    for length in 0..pak.len() {
        assert!(mount(&mut Vfs::default(), &pak[..length].into()).is_err());
    }

    let mut damaged = pak.clone();
    damaged[FIRST_ENTRY + ENTRY_HEADER_SIZE - 1] ^= 1;
    assert!(matches!(read(&damaged), Err(Error::UnreadableEntry(offset)) if offset == FIRST_ENTRY as u64));
    let mut damaged = pak;
    // Behind the encrypted part.
    let damaged_byte = FIRST_ENTRY + ENTRY_HEADER_SIZE + 8 + 24 + 4;
    damaged[damaged_byte] ^= 1;
    assert!(matches!(read(&damaged), Err(Error::Checksum)));
}
