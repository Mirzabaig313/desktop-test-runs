//! Readers for the binaries of a desktop build: ELF for Linux ([`elf`]) and PE for Windows
//! ([`pe`]). They read only what the build's checks need.
//!
//! A binary is untrusted. Offsets, sizes and counts are checked before use, and every count has a
//! limit. An error names the field, never a value from the file. Names that are returned are
//! printable ASCII, so callers may print them.
//!
//! The readers go through a [`ByteSource`] in pieces of at most [`MAX_PIECE_BYTES`], so no file is
//! read whole.

// Malformed files must not cause a panic.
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

/// The largest piece read at once: the ELF dynamic segment with [`elf::MAX_DYNAMIC_ENTRIES`]
/// entries. Below the port's `MAX_READ_BYTES`.
pub(crate) const MAX_PIECE_BYTES: usize = 64 * 1024;

/// The longest name read from a binary, without its zero byte.
pub(crate) const MAX_NAME_BYTES: usize = 255;

/// A file that is read in ranges.
pub(crate) trait ByteSource {
    fn size(&self) -> u64;

    /// `length` bytes from `offset`, inside [`Self::size`]. A shorter answer is refused.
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

/// A file read through the port. Each read opens it again, so it must be one that nothing else
/// writes, such as the copy that ships.
pub(crate) struct BinaryFile<'a> {
    system: &'a dyn System,
    path: &'a Path,
    size: u64,
}

impl<'a> BinaryFile<'a> {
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

/// Why a binary was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinaryError {
    /// No ELF magic at the start.
    NotElf,
    /// No `MZ` at the start, or no `PE\0\0` where the DOS header points.
    NotPe,
    /// Valid, but a kind that is not read, such as a 32-bit file.
    Unsupported {
        field: &'static str,
    },
    /// Built for another processor.
    WrongMachine,
    /// The field is past the end of the file.
    PastEnd {
        field: &'static str,
    },
    /// An offset or a size of the field overflows.
    Overflow {
        field: &'static str,
    },
    /// The field has more entries than `limit`.
    TooMany {
        field: &'static str,
        limit: usize,
    },
    /// The field is larger than [`MAX_PIECE_BYTES`].
    TooLarge {
        field: &'static str,
    },
    /// The field breaks a rule of the format.
    Malformed {
        field: &'static str,
    },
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

/// Reads `length` bytes at `offset`. `field` names them in the error.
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

/// Reads the name at `offset`. Its zero byte must come within `available` bytes and
/// [`MAX_NAME_BYTES`].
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

/// Refuses an empty name and any byte that is not printable ASCII, a space too.
fn printable_name(name: &[u8], field: &'static str) -> Result<String, BinaryError> {
    if name.is_empty() || !name.iter().all(|byte| matches!(byte, 0x21..=0x7E)) {
        return Err(BinaryError::Malformed { field });
    }
    String::from_utf8(name.to_vec()).map_err(|_| BinaryError::Malformed { field })
}

/// The `N` bytes at `at`.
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

fn u16_at(bytes: &[u8], at: usize, field: &'static str) -> Result<u16, BinaryError> {
    array_at(bytes, at, field).map(u16::from_le_bytes)
}

fn u32_at(bytes: &[u8], at: usize, field: &'static str) -> Result<u32, BinaryError> {
    array_at(bytes, at, field).map(u32::from_le_bytes)
}

fn u64_at(bytes: &[u8], at: usize, field: &'static str) -> Result<u64, BinaryError> {
    array_at(bytes, at, field).map(u64::from_le_bytes)
}

fn add(left: u64, right: u64, field: &'static str) -> Result<u64, BinaryError> {
    left.checked_add(right)
        .ok_or(BinaryError::Overflow { field })
}

fn multiply(count: u64, size: u64, field: &'static str) -> Result<u64, BinaryError> {
    count
        .checked_mul(size)
        .ok_or(BinaryError::Overflow { field })
}

fn to_usize(value: u64, field: &'static str) -> Result<usize, BinaryError> {
    usize::try_from(value).map_err(|_| BinaryError::Overflow { field })
}

fn to_u64(value: usize, field: &'static str) -> Result<u64, BinaryError> {
    u64::try_from(value).map_err(|_| BinaryError::Overflow { field })
}
