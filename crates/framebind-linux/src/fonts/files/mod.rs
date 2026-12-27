//! Opening the system's font files: mapped when nobody but root can change the file, else read.
//!
//! A mapped file that another process cuts short raises `SIGBUS` when its lost pages are read, so
//! only a root-owned file below a folder that passed the start-up check is mapped
//! ([`MappedFile::open_root_owned_in`]). A user's own fonts (`~/.local/share/fonts`), and every
//! file that fails a check, are read onto the heap.

use std::path::Path;

use framebind_host::host::Log;
use framebind_host::mapped_file::{
    FolderProbe, MAX_FONT_BYTES, MappedFile, drop_writable_folders, read_font,
};
use framebind_text::FontData;

/// The folders whose fonts may be mapped, when they pass the check: the distribution's and the
/// machine's, and the host's fonts in a Flatpak sandbox, where `/usr/share/fonts` is the
/// runtime's.
pub(super) const FOLDERS: [&str; 3] = [
    "/usr/share/fonts",
    "/usr/local/share/fonts",
    "/run/host/fonts",
];

/// A font file's bytes, and how they are held.
pub(super) enum FontBytes {
    Mapped(MappedFile),
    Read(Vec<u8>),
}

impl From<FontBytes> for FontData {
    fn from(bytes: FontBytes) -> FontData {
        match bytes {
            FontBytes::Mapped(file) => FontData::new(file),
            FontBytes::Read(bytes) => FontData::from(bytes),
        }
    }
}

/// `folders` without the ones something other than root can change, checked through `probe`. Logs
/// `font_dir_skipped=<n>` when a folder that exists was dropped; a missing one is not counted.
pub(super) fn mappable_folders(
    folders: &[&'static str],
    probe: &impl FolderProbe,
    log: &Log,
) -> Vec<&'static str> {
    let kept = drop_writable_folders(folders, probe);
    let present = folders
        .iter()
        .filter(|folder| probe.status(folder).is_some())
        .count();
    // A folder that came or went between the two reads is no error.
    let skipped = present.saturating_sub(kept.len());
    if skipped > 0 {
        log(&format!("font_dir_skipped={skipped}"));
    }
    kept
}

/// The font `file`: mapped when it is root's and below one of `folders`, else read. `None` when
/// it cannot be read or is larger than [`MAX_FONT_BYTES`].
#[expect(
    unsafe_code,
    reason = "the mapping's caller answers for the file (`MappedFile::open_root_owned_in`)"
)]
pub(super) fn open_font(file: &str, folders: &[&str]) -> Option<FontBytes> {
    let path = Path::new(file);
    // SAFETY: only root can change the file (the call checks the open file), and what installs fonts
    // as root, the package managers and Flatpak, writes a new file and renames it, so the mapped one
    // keeps its bytes. That is the ground every mapped system library stands on too. This process
    // writes no font.
    unsafe { MappedFile::open_root_owned_in(path, MAX_FONT_BYTES, folders) }
        .map(FontBytes::Mapped)
        .or_else(|| read_font(path, MAX_FONT_BYTES).map(FontBytes::Read))
}

/// The folders of this machine.
#[cfg(target_os = "linux")]
pub(super) struct SystemFolders;

#[cfg(target_os = "linux")]
impl FolderProbe for SystemFolders {
    fn status(&self, folder: &str) -> Option<framebind_host::mapped_file::FolderStatus> {
        use std::os::unix::fs::MetadataExt;

        let meta = std::fs::metadata(folder).ok()?;
        Some(framebind_host::mapped_file::FolderStatus {
            owner_uid: meta.uid(),
            mode: meta.mode(),
        })
    }

    fn is_writable(&self, folder: &str) -> bool {
        rustix::fs::access(folder, rustix::fs::Access::WRITE_OK).is_ok()
    }

    fn is_on_read_only_mount(&self, folder: &str) -> bool {
        rustix::fs::statvfs(folder)
            .is_ok_and(|fs| fs.f_flag.contains(rustix::fs::StatVfsMountFlags::RDONLY))
    }
}

#[cfg(test)]
mod tests;
