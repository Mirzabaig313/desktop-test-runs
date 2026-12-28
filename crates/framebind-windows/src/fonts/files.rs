//! Opens Windows' font files. A file is mapped only if it is in the system's fonts folder and only
//! administrators can change it. Any other font, such as one a user installed, is read into memory,
//! since a program could change it while it is mapped.

use std::path::{Path, PathBuf};

use framebind_host::host::Log;
use framebind_host::mapped_file::{
    MAX_FONT_BYTES, MappedFile, only_administrators_change_folder, read_font,
};
use framebind_host::utf16::decode_utf16;
use framebind_text::FontData;
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;

/// `MAX_PATH`, which counts the NUL.
const MAX_FOLDER_UNITS: usize = 260;

const FONTS: &str = "Fonts";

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

/// The folders whose fonts may be mapped: the system's fonts folder, or none when others can change
/// it.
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

/// `None` when the file cannot be read or is larger than [`MAX_FONT_BYTES`].
pub(super) fn open_font(file: &str, folders: &[PathBuf]) -> Option<FontBytes> {
    let path = Path::new(file);
    MappedFile::open_administrator_owned_in(path, MAX_FONT_BYTES, folders)
        .map(FontBytes::Mapped)
        .or_else(|| read_font(path, MAX_FONT_BYTES).map(FontBytes::Read))
}

/// Asks the system and not the environment, which whoever starts the program controls.
fn windows_folder() -> Option<PathBuf> {
    let mut units = [0u16; MAX_FOLDER_UNITS];
    // SAFETY: the call writes at most the buffer's length. It returns the path's length without the
    // NUL, or the length it needs.
    let len = unsafe { GetSystemWindowsDirectoryW(Some(&mut units)) };
    let path = units.get(..usize::try_from(len).ok()?)?;
    (!path.is_empty())
        .then(|| decode_utf16(path))?
        .map(PathBuf::from)
}
