//! DirectWrite's answers: the interface's font, and the font Windows falls back to for a piece of
//! text; and the kind of a drive, which Windows' file system answers.
//!
//! The objects are counted references of the `windows` crate, released when they drop. DirectWrite
//! needs no COM start-up on the thread. It reads the text of a question by calling an object of
//! ours back ([`probe_text`]).

use std::ffi::c_void;
use std::ptr;

use framebind_host::host::Log;
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWriteCreateFactory, IDWriteFactory2, IDWriteFont,
    IDWriteFontCollection, IDWriteFontFace, IDWriteFontFallback, IDWriteFontFile,
    IDWriteLocalFontFileLoader,
};
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::core::{Interface, PCWSTR, w};

use super::probe_text::probe_text;
use super::{FontSource, MAX_FONT_PATH_UNITS, MAX_LANGUAGE_UNITS, SystemFont};

/// The interface's font family on every Windows this host runs on.
const UI_FAMILY: PCWSTR = w!("Segoe UI");

/// `DRIVE_FIXED` (`winbase.h`): a disk of this machine. A network drive is `DRIVE_REMOTE`, a
/// removable one `DRIVE_REMOVABLE`.
const DRIVE_FIXED: u32 = 3;

/// What is asked when Windows has no Segoe UI.
const LATIN_SAMPLE: &str = "a";
const LATIN_LANGUAGE: &str = "en-US";

/// DirectWrite's fonts and its fallback.
pub(super) struct DirectWrite {
    collection: IDWriteFontCollection,
    fallback: IDWriteFontFallback,
    /// Takes the line of a panic in a method DirectWrite calls.
    errors: Log,
}

impl DirectWrite {
    /// The system's fonts and fallback, or `None` when DirectWrite gives neither.
    pub(super) fn open(errors: &Log) -> Option<DirectWrite> {
        let mut collection = None;
        // SAFETY: the interface asked for is the one returned, and `collection` takes one
        // reference. The fonts are those installed now.
        let fallback = unsafe {
            let factory: IDWriteFactory2 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            factory
                .GetSystemFontCollection(&mut collection, false)
                .ok()?;
            factory.GetSystemFontFallback().ok()?
        };
        Some(DirectWrite {
            collection: collection?,
            fallback,
            errors: errors.clone(),
        })
    }

    /// The regular font of the interface's family.
    fn ui_font(&self) -> Option<IDWriteFont> {
        let (mut index, mut exists) = (0, false.into());
        // SAFETY: the name is a constant, and the two numbers outlive the call. The index is used
        // only when the family is there.
        unsafe {
            self.collection
                .FindFamilyName(UI_FAMILY, &mut index, &mut exists)
                .ok()?;
            if !exists.as_bool() {
                return None;
            }
            self.collection
                .GetFontFamily(index)
                .ok()?
                .GetFirstMatchingFont(
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                )
                .ok()
        }
    }
}

impl FontSource for DirectWrite {
    fn primary(&self) -> Option<SystemFont> {
        self.ui_font()
            .map(|font| system_font(&font))
            .or_else(|| self.fallback(LATIN_SAMPLE, LATIN_LANGUAGE))
    }

    fn fallback(&self, sample: &str, language: &str) -> Option<SystemFont> {
        let len = u32::try_from(sample.encode_utf16().count()).ok()?;
        let source = probe_text(sample, language, &self.errors);
        let (mut mapped, mut font, mut scale) = (0, None, 0.0);
        // SAFETY: `source` has `len` units from position 0 on and lives through the call, the name
        // is a constant, and the three results outlive the call. No collection means the
        // system's.
        unsafe {
            self.fallback.MapCharacters(
                &source,
                0,
                len,
                None,
                UI_FAMILY,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                &mut mapped,
                &mut font,
                &mut scale,
            )
        }
        .ok()?;
        // A font for a part of the character is none for it.
        font.filter(|_| mapped == len)
            .map(|font| system_font(&font))
    }

    fn user_language(&self) -> Vec<u16> {
        // A NUL ends the name.
        let mut name = [0u16; MAX_LANGUAGE_UNITS];
        // SAFETY: the call writes at most the buffer's length, and gives the length with the NUL,
        // or 0.
        let len = unsafe { GetUserDefaultLocaleName(&mut name) };
        let len = usize::try_from(len).unwrap_or(0).saturating_sub(1);
        name.get(..len).unwrap_or_default().to_vec()
    }

    fn is_local_drive(&self, letter: u8) -> bool {
        let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
        // SAFETY: `root` ends with its NUL and lives through the call, which reads it only.
        unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_FIXED }
    }
}

/// The file, the face and the kind of `font`. One with no file of this machine, such as a font a
/// program added from memory, has an empty path, which the chain's check refuses and counts.
fn system_font(font: &IDWriteFont) -> SystemFont {
    let unnamed = SystemFont {
        file: Vec::new(),
        face: 0,
        kind: -1,
    };
    // SAFETY: the font is live.
    let Ok(face) = (unsafe { font.CreateFontFace() }) else {
        return unnamed;
    };
    let Some(file) = font_file(&face).and_then(|file| file_path(&file)) else {
        return unnamed;
    };
    // SAFETY: the face is live; both calls read one number of it.
    let (face, kind) = unsafe { (face.GetIndex(), face.GetType().0) };
    SystemFont { file, face, kind }
}

/// The one file of `face`: a font of several files is of a kind the text crate does not read.
fn font_file(face: &IDWriteFontFace) -> Option<IDWriteFontFile> {
    let (mut count, mut file) = (0, None);
    // SAFETY: the first call writes the number of files only. The second writes that many
    // references, and runs only when it is one, which `file` takes.
    unsafe {
        face.GetFiles(&mut count, None).ok()?;
        if count != 1 {
            return None;
        }
        face.GetFiles(&mut count, Some(&mut file)).ok()?;
    }
    file
}

/// The path of `file`, without its NUL, when DirectWrite opened it from this machine's disk.
fn file_path(file: &IDWriteFontFile) -> Option<Vec<u16>> {
    let (mut key, mut key_len): (*mut c_void, u32) = (ptr::null_mut(), 0);
    // SAFETY: the key belongs to `file`, which is borrowed through every call below, and goes back
    // to the loader it came from with its own length. The path goes into `path`, whose length
    // holds the NUL that the second call asks for.
    unsafe {
        file.GetReferenceKey(&mut key, &mut key_len).ok()?;
        let loader: IDWriteLocalFontFileLoader = file.GetLoader().ok()?.cast().ok()?;
        let len = loader.GetFilePathLengthFromKey(key, key_len).ok()?;
        let len = usize::try_from(len).ok()?;
        if len > MAX_FONT_PATH_UNITS {
            return None;
        }
        let mut path = vec![0; len + 1];
        loader.GetFilePathFromKey(key, key_len, &mut path).ok()?;
        path.truncate(len);
        Some(path)
    }
}
