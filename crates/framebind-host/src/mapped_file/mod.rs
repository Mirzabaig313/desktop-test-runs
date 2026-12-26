//! Read-only mappings of system font files, so a font's bytes are pages of the file that the
//! kernel can drop and read again, not a copy on the heap (the CJK collection alone is over
//! 30 MB).
//!
//! `mmap` and `munmap` (and `lseek`, which takes the size on iOS) are declared in this crate, not
//! taken from another: a few calls and constants are all this needs (the maintainer's decision:
//! no new dependency). They are checked for the targets this crate builds for: Android on
//! aarch64 and x86_64, iOS and Mac Catalyst on aarch64, and the build machine (macOS or Linux,
//! 64-bit), where the tests run. Windows has its own half (`windows`), with its own calls and its
//! own check of who can change a file. Elsewhere nothing is mapped and every font file is read.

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

/// The whole font file, for one that is not mapped: `None` when it cannot be read, is not a
/// regular file (a directory, a device, a pipe) or is larger than `max` bytes. Symbolic links are
/// followed, and the open never waits for a pipe's writer.
pub fn read_font(path: &Path, max: u64) -> Option<Vec<u8>> {
    let file = regular_file::open_regular(path)?;
    let len = file.metadata().ok()?.len();
    if len > max {
        return None;
    }
    // One block, and a byte more than the file: the last read finds the end without growing it.
    let mut bytes = Vec::with_capacity(usize::try_from(len).ok()?.checked_add(1)?);
    // `take` also bounds a file that grows after the size check.
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

/// The largest system font, NotoSansCJK-Regular.ttc, is about 32 MB on the test phone.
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

        /// `path` mapped read-only, when it is a file under a system partition (see
        /// [`MappedFile::open`]).
        pub fn map_font(path: &Path, max: u64) -> Option<FontData> {
            MappedFile::open(path, max).map(FontData::new)
        }
    }
    _ => {
        /// `mmap` is not declared for this target, and Windows maps through its own `MappedFile`:
        /// nothing is mapped here.
        pub fn map_font(_path: &Path, _max: u64) -> Option<FontData> {
            None
        }
    }
}

#[cfg(test)]
mod tests;
