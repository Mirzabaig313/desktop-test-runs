//! Read-only mappings of system font files, whose pages the kernel can drop and read again. The
//! largest font is over 30 MB, too much for a copy on the heap.
//!
//! The few system calls are declared here for 64-bit Android, Linux, macOS and iOS, and separately
//! for Windows. On other systems every font is read into memory.

use std::io::Read;
use std::path::Path;

use framebind_text::FontData;

pub mod folders;
mod regular_file;
#[cfg(any(target_os = "windows", test))]
mod windows;

pub use folders::{FolderProbe, FolderStatus, drop_writable_folders};
#[cfg(target_os = "windows")]
pub use windows::{MappedFile, only_administrators_change_folder};

/// Reads a whole font file. `None` if it cannot be read, is not a regular file, or is larger than
/// `max` bytes. It follows links and never waits for a pipe's writer.
pub fn read_font(path: &Path, max: u64) -> Option<Vec<u8>> {
    let file = regular_file::open_regular(path)?;
    let len = file.metadata().ok()?.len();
    if len > max {
        return None;
    }
    // One extra byte, so that the read that finds the end does not grow the block.
    let mut bytes = Vec::with_capacity(usize::try_from(len).ok()?.checked_add(1)?);
    // Bounds a file that grows after the size check.
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

/// The largest common system font, NotoSansCJK-Regular.ttc, has about 32 MB.
pub const MAX_FONT_BYTES: u64 = 64 << 20;

cfg_select! {
    any(
        target_os = "android",
        target_os = "linux",
        target_os = "macos",
        target_os = "ios"
    ) => {
        mod mmap;

        pub use mmap::{MappedFile, under_folders};

        /// Maps `path` if it is below one of Android's system partitions (see
        /// [`MappedFile::open`]).
        pub fn map_font(path: &Path, max: u64) -> Option<FontData> {
            MappedFile::open(path, max).map(FontData::new)
        }
    }
    _ => {
        /// Maps nothing. Windows has its own `MappedFile`.
        pub fn map_font(_path: &Path, _max: u64) -> Option<FontData> {
            None
        }
    }
}

#[cfg(test)]
mod tests;
