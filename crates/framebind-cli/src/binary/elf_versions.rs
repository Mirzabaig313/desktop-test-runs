//! The versions of glibc's symbols a Linux binary was linked with, from the table `DT_VERNEED` names.
//! The source of `Elf64_Verneed` and `Elf64_Vernaux` is the LSB Core specification's "Symbol
//! Versioning" chapter
//! (<https://refspecs.linuxfoundation.org/LSB_5.0.0/LSB-Core-generic/LSB-Core-generic/symversion.html>).
//! The dynamic loader refuses a program that names a version its glibc lacks, so the newest one
//! named is the oldest glibc the program starts on.
//!
//! Each record gives the distance to the next one. A distance of 0 is read as the end, which the
//! chapter does not state. The records read are counted,
//! so no table keeps the reader going.

use super::elf::{Dynamic, Segment, file_offset, string_table};
use super::{BinaryError, ByteSource, add, piece, to_u64, u16_at, u32_at};

/// The most libraries of the table read, and the most versions over all of them. A linker writes a
/// few libraries and about a dozen versions.
pub(crate) const MAX_VERSION_FILES: usize = 256;
pub(crate) const MAX_VERSIONS: usize = 1_024;

/// The length of either record.
const RECORD_BYTES: usize = 16;

const FIELD: &str = "version table";

/// The newest `GLIBC_<major>.<minor>` of the table; none when the binary has no table or names no
/// such version. Other names (`GCC_3.0`, `GLIBC_ABI_DT_RELR`) are passed over.
pub(super) fn newest_glibc<S: ByteSource + ?Sized>(
    source: &S,
    loads: &[Segment],
    dynamic: &Dynamic,
) -> Result<Option<(u32, u32)>, BinaryError> {
    let (address, files) = match (dynamic.versions, dynamic.version_files) {
        (None, None) => return Ok(None),
        (Some(address), Some(files)) => (address, files),
        _ => return Err(BinaryError::Malformed { field: FIELD }),
    };
    if files > to_u64(MAX_VERSION_FILES, FIELD)? {
        return Err(BinaryError::TooMany {
            field: "version table's libraries",
            limit: MAX_VERSION_FILES,
        });
    }
    let names = string_table(source, loads, dynamic)?;
    let mut newest = None;
    let mut left = MAX_VERSIONS;
    let mut file = address;
    for _ in 0..files {
        let record = record_at(source, loads, file)?;
        let mut version = step(file, u32_at(&record, 8, FIELD)?)?;
        for _ in 0..u16_at(&record, 2, FIELD)? {
            left = left.checked_sub(1).ok_or(BinaryError::TooMany {
                field: FIELD,
                limit: MAX_VERSIONS,
            })?;
            let entry = record_at(source, loads, version)?;
            let name = names.name(source, u64::from(u32_at(&entry, 8, FIELD)?), FIELD)?;
            newest = newest.max(glibc_version(&name));
            let next = u32_at(&entry, 12, FIELD)?;
            if next == 0 {
                break;
            }
            version = step(version, next)?;
        }
        let next = u32_at(&record, 12, FIELD)?;
        if next == 0 {
            break;
        }
        file = step(file, next)?;
    }
    Ok(newest)
}

/// The record at memory `address`.
fn record_at<S: ByteSource + ?Sized>(
    source: &S,
    loads: &[Segment],
    address: u64,
) -> Result<Vec<u8>, BinaryError> {
    let offset = file_offset(loads, address, to_u64(RECORD_BYTES, FIELD)?, FIELD)?;
    piece(source, offset, RECORD_BYTES, FIELD)
}

/// The address `distance` after the record at `address`.
fn step(address: u64, distance: u32) -> Result<u64, BinaryError> {
    add(address, u64::from(distance), FIELD)
}

/// `GLIBC_2.34` and `GLIBC_2.2.5` as `(2, 34)` and `(2, 2)`.
fn glibc_version(name: &str) -> Option<(u32, u32)> {
    let mut parts = name.strip_prefix("GLIBC_")?.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}
