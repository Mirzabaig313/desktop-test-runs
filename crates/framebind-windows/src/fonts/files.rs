//! Opening a font file of Windows: mapped when it is in the fonts folder and only administrators
//! can change it, else read.
//!
//! A font a user installed for themselves is in a folder of their own, which every program they
//! run can write, so it is read onto the heap, as is every file that fails a check.

use std::path::{Path, PathBuf};

use framebind_host::host::Log;
use framebind_host::mapped_file::{
    MAX_FONT_BYTES, MappedFile, only_administrators_change_folder, read_font,
};
use framebind_host::utf16::decode_utf16;
use framebind_text::FontData;
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;

/// The longest path of Windows' own folder, in UTF-16 units with its NUL (`MAX_PATH`).
const MAX_FOLDER_UNITS: usize = 260;

/// The fonts folder, in Windows' own.
const FONTS: &str = "Fonts";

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

/// The folders whose fonts may be mapped: the fonts folder, or none when others can change it,
/// which logs `font_dir_skipped=1`.
pub(super) fn font_folders(log: &Log) -> Vec<PathBuf> {
    let Some(folder) = windows_folder().map(|windows| windows.join(FONTS)) else {
        return Vec::new();
    };
    if !only_administrators_change_folder(&folder) {
        log("font_dir_skipped=1");
        return Vec::new();
    }
    vec![folder]
}

/// The font `file`: mapped when it is below one of `folders` and only administrators can change
/// it, else read. `None` when it cannot be read or is larger than [`MAX_FONT_BYTES`].
pub(super) fn open_font(file: &str, folders: &[PathBuf]) -> Option<FontBytes> {
    let path = Path::new(file);
    MappedFile::open_administrator_owned_in(path, MAX_FONT_BYTES, folders)
        .map(FontBytes::Mapped)
        .or_else(|| read_font(path, MAX_FONT_BYTES).map(FontBytes::Read))
}

/// Windows' own folder, asked of the system: the environment, which names it too, is whatever
/// started this program wrote there.
fn windows_folder() -> Option<PathBuf> {
    let mut units = [0u16; MAX_FOLDER_UNITS];
    // SAFETY: the call writes at most the buffer's length, and gives the path's length without
    // its NUL, or the length it needs.
    let len = unsafe { GetSystemWindowsDirectoryW(Some(&mut units)) };
    let path = units.get(..usize::try_from(len).ok()?)?;
    (!path.is_empty())
        .then(|| decode_utf16(path))?
        .map(PathBuf::from)
}
