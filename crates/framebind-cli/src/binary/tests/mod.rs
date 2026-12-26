//! The readers' shared parts: the slice source, the piece and name rules, and the helpers both
//! formats' tests use (a source that records its reads, the overwrite runs, the field writers).

pub(crate) mod elf;
pub(crate) mod pe;

use std::cell::Cell;
use std::io;
use std::path::Path;

use super::{BinaryError, BinaryFile, ByteSource, MAX_NAME_BYTES, MAX_PIECE_BYTES, name_at, piece};
use crate::system::fake::FakeSystem;
use crate::system::{MAX_READ_BYTES, Os};

/// A source over `bytes` that keeps the longest read asked of it.
pub(super) struct Recording<'a> {
    bytes: &'a [u8],
    longest: Cell<usize>,
}

impl<'a> Recording<'a> {
    pub(super) const fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            longest: Cell::new(0),
        }
    }

    pub(super) fn longest(&self) -> usize {
        self.longest.get()
    }
}

impl ByteSource for Recording<'_> {
    fn size(&self) -> u64 {
        self.bytes.size()
    }

    fn read_at(&self, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        self.longest.set(self.longest.get().max(length));
        self.bytes.read_at(offset, length)
    }
}

/// Calls `read` on `bytes` with every run of 1, 2, 4 and 8 bytes overwritten with `0xFF` and
/// with `0x80`, one run at a time. A reader that indexes or adds without a check panics here
/// (debug builds check every sum); one that allocates by a count it has not capped runs out of
/// memory.
pub(super) fn overwrite_every_run<T>(bytes: &[u8], read: impl Fn(&[u8]) -> T) {
    for width in [1, 2, 4, 8] {
        for value in [0xFF, 0x80] {
            for start in 0..bytes.len() {
                let mut changed = bytes.to_vec();
                let end = (start + width).min(changed.len());
                changed[start..end].fill(value);
                let _ = read(&changed);
            }
        }
    }
}

pub(super) fn put_u16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

pub(super) fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

pub(super) fn put_u64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// The field a refusal names; empty for one that names none.
pub(super) fn field_of(error: BinaryError) -> &'static str {
    match error {
        BinaryError::Unsupported { field }
        | BinaryError::PastEnd { field }
        | BinaryError::Overflow { field }
        | BinaryError::TooMany { field, .. }
        | BinaryError::TooLarge { field }
        | BinaryError::Malformed { field } => field,
        BinaryError::NotElf
        | BinaryError::NotPe
        | BinaryError::WrongMachine
        | BinaryError::Read(_) => "",
    }
}

#[test]
fn a_slice_reads_the_asked_range() {
    let bytes = [1_u8, 2, 3, 4];
    let source: &[u8] = &bytes;
    assert_eq!(source.size(), 4);
    assert_eq!(source.read_at(1, 2).expect("inside"), [2, 3]);
    assert!(source.read_at(3, 2).is_err());
    assert!(source.read_at(u64::MAX, 1).is_err());
}

#[test]
fn a_piece_past_the_end_is_refused() {
    let bytes = [0_u8; 8];
    assert_eq!(
        piece(bytes.as_slice(), 4, 5, "header"),
        Err(BinaryError::PastEnd { field: "header" })
    );
    assert_eq!(piece(bytes.as_slice(), 4, 4, "header"), Ok(vec![0; 4]));
}

#[test]
fn an_overflowing_piece_is_refused() {
    let bytes = [0_u8; 8];
    assert_eq!(
        piece(bytes.as_slice(), u64::MAX, 2, "header"),
        Err(BinaryError::Overflow { field: "header" })
    );
}

#[test]
fn a_piece_over_the_read_bound_is_refused() {
    let bytes = vec![0_u8; MAX_PIECE_BYTES + 1];
    assert_eq!(
        piece(bytes.as_slice(), 0, MAX_PIECE_BYTES + 1, "table"),
        Err(BinaryError::TooLarge { field: "table" })
    );
    assert!(piece(bytes.as_slice(), 0, MAX_PIECE_BYTES, "table").is_ok());
}

#[test]
fn the_piece_bound_fits_the_port() {
    assert!(u64::try_from(MAX_PIECE_BYTES).expect("fits") <= MAX_READ_BYTES);
}

/// A source that answers fewer bytes than asked, as a file cut between `size` and the read.
struct Shrinking;

impl ByteSource for Shrinking {
    fn size(&self) -> u64 {
        16
    }

    fn read_at(&self, _offset: u64, length: usize) -> io::Result<Vec<u8>> {
        Ok(vec![0; length.saturating_sub(1)])
    }
}

#[test]
fn a_short_answer_is_refused() {
    assert_eq!(
        piece(&Shrinking, 0, 8, "header"),
        Err(BinaryError::PastEnd { field: "header" })
    );
}

#[test]
fn a_name_reads_to_its_zero_byte() {
    let bytes = b"\0libc.so.6\0libm.so.6\0";
    assert_eq!(
        name_at(bytes.as_slice(), 1, 20, "name"),
        Ok("libc.so.6".to_owned())
    );
}

#[test]
fn a_name_without_its_end_is_refused() {
    let bytes = b"libc.so.6\0";
    let refused = Err(BinaryError::Malformed { field: "name" });
    assert_eq!(name_at(bytes.as_slice(), 0, 9, "name"), refused);
    assert_eq!(name_at(b"libc".as_slice(), 0, 9, "name"), refused);
}

#[test]
fn an_empty_or_unprintable_name_is_refused() {
    let refused = Err(BinaryError::Malformed { field: "name" });
    assert_eq!(name_at(b"\0".as_slice(), 0, 1, "name"), refused);
    assert_eq!(name_at(b"lib c\0".as_slice(), 0, 6, "name"), refused);
    assert_eq!(name_at(b"lib\x1b\0".as_slice(), 0, 5, "name"), refused);
    assert_eq!(name_at(b"lib\xC3\xA9\0".as_slice(), 0, 6, "name"), refused);
}

#[test]
fn a_name_over_the_bound_is_refused() {
    let mut long = vec![b'a'; MAX_NAME_BYTES];
    long.push(0);
    assert_eq!(
        name_at(long.as_slice(), 0, 4096, "name").map(|name| name.len()),
        Ok(MAX_NAME_BYTES)
    );
    long.insert(0, b'a');
    assert_eq!(
        name_at(long.as_slice(), 0, 4096, "name"),
        Err(BinaryError::Malformed { field: "name" })
    );
}

#[test]
fn a_name_past_the_end_is_refused() {
    assert_eq!(
        name_at(b"a\0".as_slice(), 3, 4, "name"),
        Err(BinaryError::PastEnd { field: "name" })
    );
}

#[test]
fn every_sentence_is_fixed_ascii() {
    let errors = [
        BinaryError::NotElf,
        BinaryError::NotPe,
        BinaryError::Unsupported { field: "ELF class" },
        BinaryError::WrongMachine,
        BinaryError::PastEnd { field: "a" },
        BinaryError::Overflow { field: "a" },
        BinaryError::TooMany {
            field: "a",
            limit: 4,
        },
        BinaryError::TooLarge { field: "a" },
        BinaryError::Malformed { field: "a" },
        BinaryError::Read(io::ErrorKind::PermissionDenied),
    ];
    for error in errors {
        let sentence = error.to_string();
        assert!(sentence.starts_with("the "), "{sentence}");
        assert!(sentence.is_ascii(), "{sentence}");
    }
    assert_eq!(
        BinaryError::Read(io::ErrorKind::PermissionDenied).to_string(),
        "the binary could not be read"
    );
}

#[test]
fn a_built_file_is_read_through_the_port() {
    let path = Path::new("/out/app");
    let mut fake = FakeSystem::new(Os::Linux);
    fake.file(path, b"0123456789");
    let file = BinaryFile::open(&fake, path).expect("opened");
    assert_eq!(file.size(), 10);
    assert_eq!(piece(&file, 7, 3, "part").expect("read"), b"789");
    assert_eq!(
        piece(&file, 8, 3, "part"),
        Err(BinaryError::PastEnd { field: "part" })
    );
    let missing = BinaryFile::open(&fake, Path::new("/out/none"));
    assert_eq!(
        missing.err(),
        Some(BinaryError::Read(io::ErrorKind::NotFound))
    );
}
