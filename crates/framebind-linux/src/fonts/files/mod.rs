//! Opens font files.
//!
//! If another process cuts a mapped file short, reading the lost pages raises `SIGBUS`. So only
//! files that root alone can change are mapped. The user's own fonts are read into memory.

use std::path::Path;

use framebind_host::host::Log;
use framebind_host::mapped_file::{
    FolderProbe, MAX_FONT_BYTES, MappedFile, drop_writable_folders, read_font,
};
use framebind_text::FontData;

/// Folders whose fonts may be mapped. In a Flatpak sandbox the host's fonts are in
/// `/run/host/fonts`.
pub(super) const FOLDERS: [&str; 3] = [
    "/usr/share/fonts",
    "/usr/local/share/fonts",
    "/run/host/fonts",
];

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

/// Drops the folders that someone other than root can change. Logs `font_dir_skipped=<n>` for those
/// that exist.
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
    // A folder may come or go between the two reads.
    let skipped = present.saturating_sub(kept.len());
    if skipped > 0 {
        log(&format!("font_dir_skipped={skipped}"));
    }
    kept
}

/// Maps or reads `file`. `None` if it cannot be read or is larger than [`MAX_FONT_BYTES`].
#[expect(
    unsafe_code,
    reason = "the mapping's caller answers for the file (`MappedFile::open_root_owned_in`)"
)]
pub(super) fn open_font(file: &str, folders: &[&str]) -> Option<FontBytes> {
    let path = Path::new(file);
    // SAFETY: the call checks that only root can change the open file. Package managers and Flatpak
    // replace fonts by renaming a new file over them, so the mapped one keeps its bytes. This
    // process writes no font.
    unsafe { MappedFile::open_root_owned_in(path, MAX_FONT_BYTES, folders) }
        .map(FontBytes::Mapped)
        .or_else(|| read_font(path, MAX_FONT_BYTES).map(FontBytes::Read))
}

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
