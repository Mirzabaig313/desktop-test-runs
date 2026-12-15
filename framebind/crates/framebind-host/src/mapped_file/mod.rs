//! Read-only mappings of system font files, so a font's bytes are pages of the file that the
//! kernel can drop and read again, not a copy on the heap (the CJK collection alone is over
//! 30 MB).
//!
//! `mmap` and `munmap` (and `lseek`, which takes the size on iOS) are declared in this crate, not
//! taken from another: a few calls and constants are all this needs (the maintainer's decision:
//! no new dependency). They are checked for the targets this crate builds for: Android on
//! aarch64 and x86_64, iOS and Mac Catalyst on aarch64, and the build machine (macOS or Linux,
//! 64-bit), where the tests run. Elsewhere nothing is mapped and every font file is read.

use std::path::Path;

use framebind_text::FontData;

pub mod folders;

pub use folders::{FolderProbe, FolderStatus, drop_writable_folders};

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
        /// `mmap` is not declared for this target: every font file is read.
        pub fn map_font(_path: &Path, _max: u64) -> Option<FontData> {
            None
        }
    }
}
