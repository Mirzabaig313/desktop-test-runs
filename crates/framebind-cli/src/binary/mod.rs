//! Readers of the two kinds of binary a desktop build makes: the ELF file of a Linux build
//! ([`elf`]) and the PE file of a Windows build ([`pe`]). Each reads only the fields the build's
//! checks need: the libraries the binary loads, where it searches for them, its processor, and on
//! Windows its subsystem, its load flags, whether it carries a version resource and whether it names
//! a folder of its PDB file.
//!
//! A binary is untrusted input. Every offset, size and count read from it is checked against the
//! file's size with checked arithmetic before a read, every count has a named limit, and a
//! malformed file is refused with a fixed sentence ([`BinaryError`]) that names the field, never
//! a byte read from the file. A name the reader returns (a library, a DLL) is printable ASCII of
//! at most [`MAX_NAME_BYTES`], so a caller may print it.
//!
//! The readers are pure: they read through a [`ByteSource`], in ranges of at most
//! [`MAX_PIECE_BYTES`], so a binary of any size is checked without being read whole, and the
//! tests read bytes built in memory. [`any_piece`] searches a file of any kind in the same pieces.

// No index and no unchecked arithmetic on a value read from a file: every read goes through the
// `get`-based readers below, every sum through `checked_*`, so the readers cannot panic.
#![cfg_attr(
    not(test),
    deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)
)]

pub(crate) mod elf;
mod elf_versions;
pub(crate) mod pe;
mod scan;

#[cfg(test)]
pub(crate) mod tests;

use std::fmt;
use std::io;
use std::path::Path;

use crate::system::System;
pub(crate) use scan::any_piece;

/// The most bytes the readers ask a [`ByteSource`] for at once: the largest piece is the ELF
/// dynamic segment at [`elf::MAX_DYNAMIC_ENTRIES`] entries of 16 bytes. It is under the port's
/// `MAX_READ_BYTES`, so one read of the port serves each piece.
pub(crate) const MAX_PIECE_BYTES: usize = 64 * 1024;

/// The most bytes of one name read from a binary (a needed library, an imported DLL), without
/// its ending zero byte.
pub(crate) const MAX_NAME_BYTES: usize = 255;

/// A file read by range: the port's file in the build routes ([`BinaryFile`]), a byte slice in the tests.
pub(crate) trait ByteSource {
    /// The file's length in bytes.
    fn size(&self) -> u64;

    /// `length` bytes from `offset`. The readers ask only for ranges inside [`Self::size`]; an
    /// answer with fewer bytes is refused as a file that ends early.
    fn read_at(&self, offset: u64, length: usize) -> io::Result<Vec<u8>>;
}

impl ByteSource for [u8] {
    fn size(&self) -> u64 {
        u64::try_from(self.len()).unwrap_or(u64::MAX)
    }

    fn read_at(&self, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        let start = usize::try_from(offset).map_err(|_| io::ErrorKind::UnexpectedEof)?;
        let end = start
            .checked_add(length)
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        self.get(start..end)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }
}

/// A built binary read through the port, for the build routes. Its size is the one it had when
/// it was opened here, and each piece opens it again: a route checks the copy it ships, in the
/// folder it just made, and not the file cargo may still replace.
pub(crate) struct BinaryFile<'a> {
    system: &'a dyn System,
    path: &'a Path,
    size: u64,
}

impl<'a> BinaryFile<'a> {
    /// The file at `path`.
    pub(crate) fn open(system: &'a dyn System, path: &'a Path) -> Result<Self, BinaryError> {
        let size = system
            .file_size(path)
            .map_err(|error| BinaryError::Read(error.kind()))?;
        Ok(Self { system, path, size })
    }
}

impl ByteSource for BinaryFile<'_> {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&self, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        self.system.read_at(self.path, offset, length)
    }
}

/// Why a binary was refused. Each sentence names a field of the format, never a value read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinaryError {
    /// The file does not start with the ELF magic.
    NotElf,
    /// The file does not start with `MZ`, or holds no `PE\0\0` where its DOS header points.
    NotPe,
    /// The field holds a value of the format that the tool does not read (a 32-bit or
    /// big-endian ELF file, a PE32 file).
    Unsupported { field: &'static str },
    /// The binary is for another processor than the build's target.
    WrongMachine,
    /// The field lies past the end of the file.
    PastEnd { field: &'static str },
    /// An offset or size of the field does not fit 64 bits when added up.
    Overflow { field: &'static str },
    /// The field holds more entries than the named limit.
    TooMany { field: &'static str, limit: usize },
    /// The field is larger than one read of [`MAX_PIECE_BYTES`].
    TooLarge { field: &'static str },
    /// The field breaks a rule of the format: a wrong size, a second copy, a missing end, an
    /// address no segment or section holds, a name that is not printable ASCII.
    Malformed { field: &'static str },
    /// The file could not be read.
    Read(io::ErrorKind),
}

impl fmt::Display for BinaryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotElf => formatter.write_str("the file is not an ELF file"),
            Self::NotPe => formatter.write_str("the file is not a PE file"),
            Self::Unsupported { field } => {
                write!(
                    formatter,
                    "the {field} holds a kind this tool does not read"
                )
            }
            Self::WrongMachine => formatter.write_str("the binary is for another processor"),
            Self::PastEnd { field } => {
                write!(formatter, "the {field} lies past the end of the file")
            }
            Self::Overflow { field } => write!(formatter, "the {field} overflows"),
            Self::TooMany { field, limit } => {
                write!(formatter, "the {field} holds more than {limit} entries")
            }
            Self::TooLarge { field } => {
                write!(formatter, "the {field} is larger than this tool reads")
            }
            Self::Malformed { field } => write!(formatter, "the {field} is malformed"),
            Self::Read(_) => formatter.write_str("the binary could not be read"),
        }
    }
}

impl std::error::Error for BinaryError {}

/// The `length` bytes at `offset` of `source`, `field` naming them in a refusal: refused when
/// the range overflows, leaves the file or is longer than [`MAX_PIECE_BYTES`].
fn piece<S: ByteSource + ?Sized>(
    source: &S,
    offset: u64,
    length: usize,
    field: &'static str,
) -> Result<Vec<u8>, BinaryError> {
    if length > MAX_PIECE_BYTES {
        return Err(BinaryError::TooLarge { field });
    }
    let end = add(offset, to_u64(length, field)?, field)?;
    if end > source.size() {
        return Err(BinaryError::PastEnd { field });
    }
    let bytes = source
        .read_at(offset, length)
        .map_err(|error| BinaryError::Read(error.kind()))?;
    if bytes.len() == length {
        Ok(bytes)
    } else {
        Err(BinaryError::PastEnd { field })
    }
}

/// The name that starts at `offset`, read up to its zero byte, which must come within
/// `available` bytes (the rest of its table) and within [`MAX_NAME_BYTES`]. An empty name, or one
/// with a byte that is not printable ASCII (a space or a control byte among them), is refused.
fn name_at<S: ByteSource + ?Sized>(
    source: &S,
    offset: u64,
    available: u64,
    field: &'static str,
) -> Result<String, BinaryError> {
    let most = to_u64(MAX_NAME_BYTES, field)?.saturating_add(1);
    let length = to_usize(available.min(most), field)?;
    let length = length.min(to_usize(source.size().saturating_sub(offset), field)?);
    let bytes = piece(source, offset, length, field)?;
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .ok_or(BinaryError::Malformed { field })?;
    let name = bytes.get(..end).ok_or(BinaryError::Malformed { field })?;
    printable_name(name, field)
}

/// `name` as a string: refused when it is empty or holds a byte that is not printable ASCII (a
/// space, a zero or another control byte among them).
fn printable_name(name: &[u8], field: &'static str) -> Result<String, BinaryError> {
    if name.is_empty() || !name.iter().all(|byte| matches!(byte, 0x21..=0x7E)) {
        return Err(BinaryError::Malformed { field });
    }
    String::from_utf8(name.to_vec()).map_err(|_| BinaryError::Malformed { field })
}

/// The `N` bytes at `at` of `bytes`.
fn array_at<const N: usize>(
    bytes: &[u8],
    at: usize,
    field: &'static str,
) -> Result<[u8; N], BinaryError> {
    let end = at.checked_add(N).ok_or(BinaryError::Overflow { field })?;
    bytes
        .get(at..end)
        .and_then(|slice| <[u8; N]>::try_from(slice).ok())
        .ok_or(BinaryError::PastEnd { field })
}

/// The little-endian `u16` at `at` of `bytes`.
fn u16_at(bytes: &[u8], at: usize, field: &'static str) -> Result<u16, BinaryError> {
    array_at(bytes, at, field).map(u16::from_le_bytes)
}

/// The little-endian `u32` at `at` of `bytes`.
fn u32_at(bytes: &[u8], at: usize, field: &'static str) -> Result<u32, BinaryError> {
    array_at(bytes, at, field).map(u32::from_le_bytes)
}

/// The little-endian `u64` at `at` of `bytes`.
fn u64_at(bytes: &[u8], at: usize, field: &'static str) -> Result<u64, BinaryError> {
    array_at(bytes, at, field).map(u64::from_le_bytes)
}

/// `left + right`, refused when it overflows.
fn add(left: u64, right: u64, field: &'static str) -> Result<u64, BinaryError> {
    left.checked_add(right)
        .ok_or(BinaryError::Overflow { field })
}

/// `count * size`, refused when it overflows.
fn multiply(count: u64, size: u64, field: &'static str) -> Result<u64, BinaryError> {
    count
        .checked_mul(size)
        .ok_or(BinaryError::Overflow { field })
}

/// `value` as a `usize`, refused when it does not fit.
fn to_usize(value: u64, field: &'static str) -> Result<usize, BinaryError> {
    usize::try_from(value).map_err(|_| BinaryError::Overflow { field })
}

/// `value` as a `u64`, refused when it does not fit.
fn to_u64(value: usize, field: &'static str) -> Result<u64, BinaryError> {
    u64::try_from(value).map_err(|_| BinaryError::Overflow { field })
}
