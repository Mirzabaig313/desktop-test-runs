//! The fonts the shell passes to `framebind_host_create`: the primary font, the files of CoreText's
//! cascade list, and one probe per script, the font CoreText picked for a sample character.
//!
//! The paths are not trusted. A file is mapped only from the allowed font folders. A bad primary
//! entry refuses the host, and a fallback outside the folders is skipped. Fallback files are mapped
//! when text first needs them, on the font worker.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use framebind_host::mapped_file::{MappedFile, under_folders};
use framebind_text::{ChainFont, FaceName, FontCollection, FontData, TextError};

use crate::codes::{
    FONT_PRIMARY, FONT_PROBE_CHINESE_HONG_KONG, FONT_PROBE_CHINESE_SIMPLIFIED,
    FONT_PROBE_CHINESE_TRADITIONAL, FONT_PROBE_DEVANAGARI, FONT_PROBE_EMOJI, FONT_PROBE_JAPANESE,
    FONT_PROBE_KOREAN, FONT_PROBE_THAI,
};
use crate::{MAX_FONT_ENTRIES, MAX_MAPPED_FONT_BYTES};

/// The system's fonts, and the framework folder with PingFang, the Chinese fonts. Both are on the
/// sealed system volume. `/Library/Fonts` is not here, since an administrator can write it. A path
/// has to lie below a folder as given, and again with its links resolved.
pub(crate) const ALLOWED_FONT_DIRS: &[&str] = &[
    "/System/Library/Fonts",
    "/System/Library/PrivateFrameworks/FontServices.framework",
];

/// The variables that name a simulator runtime's root, in the order they are read. Not checked in a
/// simulator.
const SIMULATOR_ROOT_VARS: [&str; 2] = ["SIMULATOR_ROOT", "IPHONE_SIMULATOR_ROOT"];

/// In a simulator, CoreText gives paths inside the runtime's root. `None` in any other build,
/// whatever the environment holds.
pub(crate) fn simulator_root(lookup: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if !cfg!(target_env = "sim") {
        return None;
    }
    root_from_environment(lookup)
}

/// The first variable with a usable root. Built for every target, so that the Mac's tests run it.
fn root_from_environment(lookup: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    SIMULATOR_ROOT_VARS.iter().find_map(|name| {
        lookup(name)
            .map(PathBuf::from)
            .filter(|root| is_plain_root(root))
    })
}

/// [`ALLOWED_FONT_DIRS`] and, with a simulator `root`, the same folders below it, as written and
/// with its links resolved.
///
/// The root is trusted to be read-only. A writable one would let a file change while it is mapped.
/// Whoever sets the environment of a simulator build controls the process anyway.
pub(crate) fn allowed_font_dirs(root: Option<&Path>) -> Vec<String> {
    let mut dirs: Vec<String> = ALLOWED_FONT_DIRS
        .iter()
        .map(|dir| (*dir).to_owned())
        .collect();
    let Some(root) = root.filter(|root| is_plain_root(root)) else {
        return dirs;
    };
    let resolved = std::fs::canonicalize(root).ok();
    for base in [Some(root), resolved.as_deref()].into_iter().flatten() {
        for allowed in ALLOWED_FONT_DIRS {
            let below = base.join(allowed.trim_start_matches('/'));
            let Some(dir) = below.to_str().map(str::to_owned) else {
                continue;
            };
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    dirs
}

/// Whether `root` is an absolute UTF-8 path other than `/`, with no `.` or `..`.
fn is_plain_root(root: &Path) -> bool {
    if root.to_str().is_none() {
        return false;
    }
    let mut parts = root.components();
    parts.next() == Some(Component::RootDir)
        && parts.clone().next().is_some()
        && parts.all(|part| matches!(part, Component::Normal(_)))
}

/// Longest path of an entry, in bytes: Darwin's `PATH_MAX`.
pub(crate) const MAX_FONT_PATH_BYTES: usize = 1024;

/// Longest PostScript name of an entry, in bytes. The format allows 63.
pub(crate) const MAX_POSTSCRIPT_NAME_BYTES: usize = 128;

/// Longest locale tag, in bytes.
pub(crate) const MAX_LOCALE_BYTES: usize = 64;

/// `FramebindFontEntry` in `framebind_host.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FontEntry {
    pub(crate) path: *const u8,
    pub(crate) path_len: usize,
    pub(crate) postscript_name: *const u8,
    pub(crate) postscript_name_len: usize,
    pub(crate) kind: i32,
}

pub(crate) struct Collected {
    pub(crate) fonts: FontCollection,
    /// The faces mapped at the start, the primary's.
    pub(crate) faces: usize,
    /// The fallback entries outside the allowed folders.
    pub(crate) skipped: usize,
    /// The fallback faces that are read when text needs them.
    pub(crate) chain: usize,
    /// False when the thread that reads them did not start, and no fallback font ever draws.
    pub(crate) worker: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FontRefusal {
    /// More than [`MAX_FONT_ENTRIES`].
    TooManyEntries,
    /// A bad pointer, length, kind or text, or a primary path outside the allowed folders.
    BadEntry,
    PrimaryCount,
    /// The primary file does not open, is empty or too large, or lacks the face that was named.
    Unreadable,
    BadFont,
}

impl FontRefusal {
    pub(crate) fn log_line(self) -> &'static str {
        match self {
            FontRefusal::TooManyEntries => "font_error=TooManyEntries",
            FontRefusal::BadEntry => "font_error=BadEntry",
            FontRefusal::PrimaryCount => "font_error=PrimaryCount",
            FontRefusal::Unreadable => "font_error=Unreadable",
            FontRefusal::BadFont => "font_error=BadFont",
        }
    }
}

/// The language tag of a probe kind, which steers a script to its font and orders Han for the
/// user's language. The script subtags are needed: `th` or `hi` alone steers nothing.
pub(crate) fn probe_tag(kind: i32) -> Option<&'static str> {
    Some(match kind {
        FONT_PROBE_JAPANESE => "ja",
        FONT_PROBE_CHINESE_SIMPLIFIED => "zh-Hans",
        FONT_PROBE_CHINESE_TRADITIONAL => "zh-Hant",
        FONT_PROBE_CHINESE_HONG_KONG => "zh-Hant-HK",
        FONT_PROBE_KOREAN => "ko",
        FONT_PROBE_THAI => "th-Thai",
        FONT_PROBE_DEVANAGARI => "hi-Deva",
        FONT_PROBE_EMOJI => "und-Zsye",
        _ => return None,
    })
}

/// A decoded entry. The name is empty for none. `Debug` prints lengths, never the text.
pub(crate) struct Entry {
    path: String,
    name: String,
    kind: i32,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("kind", &self.kind)
            .field("path_len", &self.path.len())
            .field("name_len", &self.name.len())
            .finish()
    }
}

impl Entry {
    fn is_primary(&self) -> bool {
        self.kind == FONT_PRIMARY
    }

    /// The face of the PostScript name, else the file's first.
    fn face(&self) -> FaceName {
        if self.name.is_empty() {
            FaceName::Index(0)
        } else {
            FaceName::PostScript(self.name.clone())
        }
    }

    fn chain_font(&self) -> ChainFont {
        let langs = probe_tag(self.kind)
            .map(str::to_owned)
            .into_iter()
            .collect();
        ChainFont::new(self.path.clone(), self.face(), langs)
    }
}

/// `None` for a length above `max` and for a null pointer with a length. With a length of 0 the
/// pointer does not matter.
///
/// # Safety
/// A pointer that is not null points to `len` bytes that are readable for `'a`.
unsafe fn bytes_at<'a>(ptr: *const u8, len: usize, max: usize) -> Option<&'a [u8]> {
    if len > max {
        return None;
    }
    if len == 0 {
        return Some(&[]);
    }
    if ptr.is_null() {
        return None;
    }
    // SAFETY: not null, and the caller gives `len` readable bytes for `'a`.
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// The user's first language as a UTF-8 tag, empty for none. Fonts for it come first in the chain.
///
/// # Safety
/// `locale` is null (only with `len` of 0) or points to `len` bytes readable for the call.
pub(crate) unsafe fn read_locale<'a>(locale: *const u8, len: usize) -> Option<&'a str> {
    // SAFETY: the caller's duty.
    let bytes = unsafe { bytes_at(locale, len, MAX_LOCALE_BYTES) }?;
    std::str::from_utf8(bytes).ok()
}

/// `None` for an unknown kind, a path that is empty or holds a NUL, and text that is not UTF-8.
///
/// # Safety
/// The entry's pointers satisfy [`bytes_at`]'s contract for their lengths.
unsafe fn decode(entry: &FontEntry) -> Option<Entry> {
    if !(FONT_PRIMARY..=FONT_PROBE_EMOJI).contains(&entry.kind) {
        return None;
    }
    // SAFETY: the caller's duty.
    let path = unsafe { bytes_at(entry.path, entry.path_len, MAX_FONT_PATH_BYTES) }?;
    // SAFETY: as above.
    let name = unsafe {
        bytes_at(
            entry.postscript_name,
            entry.postscript_name_len,
            MAX_POSTSCRIPT_NAME_BYTES,
        )
    }?;
    let name = std::str::from_utf8(name).ok()?;
    let path = std::str::from_utf8(path).ok()?;
    if path.is_empty() || path.contains('\0') {
        return None;
    }
    Some(Entry {
        path: path.to_owned(),
        name: name.to_owned(),
        kind: entry.kind,
    })
}

///
/// # Safety
/// `fonts` is null or points to `n` entries that are readable for the call, and the pointers in
/// each satisfy [`bytes_at`]'s contract for their lengths.
pub(crate) unsafe fn read_entries(
    fonts: *const FontEntry,
    n: usize,
) -> Result<Vec<Entry>, FontRefusal> {
    if n > MAX_FONT_ENTRIES {
        return Err(FontRefusal::TooManyEntries);
    }
    if n == 0 {
        return Ok(Vec::new());
    }
    if fonts.is_null() || !fonts.is_aligned() {
        return Err(FontRefusal::BadEntry);
    }
    // SAFETY: not null and aligned, and the caller gives `n` readable entries.
    let entries = unsafe { std::slice::from_raw_parts(fonts, n) };
    entries
        .iter()
        // SAFETY: the caller's duty.
        .map(|entry| unsafe { decode(entry) }.ok_or(FontRefusal::BadEntry))
        .collect()
}

/// `path`, when it lies below one of `folders` as given. The mapping resolves its links and checks
/// again.
pub(crate) fn checked_path<'a>(path: &'a str, folders: &[&str]) -> Option<&'a Path> {
    let path = Path::new(path);
    under_folders(path, folders).then_some(path)
}

/// Maps `file` when it lies below one of `folders`, as given and with its links resolved, and is at
/// most [`MAX_MAPPED_FONT_BYTES`] long. Every font file is opened here, so both checks run each
/// time.
pub(crate) fn open_mapped_font(file: &str, folders: &[String]) -> Option<MappedFile> {
    let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    let path = checked_path(file, &folders)?;
    // SAFETY: `folders` are on the sealed system volume, or in a simulator runtime's read-only
    // image, so nothing changes a file while it is mapped. `allowed_font_dirs` says what a false
    // root means.
    unsafe { MappedFile::open_in(path, MAX_MAPPED_FONT_BYTES, &folders) }
}

/// `locale` is the user's first language, or empty.
pub(crate) fn collection(entries: &[Entry], locale: &str) -> Result<Collected, FontRefusal> {
    let root = simulator_root(|name| std::env::var_os(name));
    collection_in(entries, &allowed_font_dirs(root.as_deref()), locale)
}

pub(crate) fn collection_in(
    entries: &[Entry],
    folders: &[String],
    locale: &str,
) -> Result<Collected, FontRefusal> {
    let own_folders = folders.to_vec();
    collection_with(
        entries,
        folders,
        locale,
        move |file| open_mapped_font(file, &own_folders),
        || {},
    )
}

/// Maps each file through `open`: the primary now, the others on the collection's worker, which
/// calls `notify` on its own thread after each answer. The host needs no call: its frames ask while
/// an answer is owed.
pub(crate) fn collection_with(
    entries: &[Entry],
    folders: &[String],
    locale: &str,
    mut open: impl FnMut(&str) -> Option<MappedFile> + Send + 'static,
    notify: impl Fn() + Send + 'static,
) -> Result<Collected, FontRefusal> {
    let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    let mut primaries = entries.iter().filter(|entry| entry.is_primary());
    let (Some(primary), None) = (primaries.next(), primaries.next()) else {
        return Err(FontRefusal::PrimaryCount);
    };
    checked_path(&primary.path, &folders).ok_or(FontRefusal::BadEntry)?;
    let (inside, outside): (Vec<&Entry>, Vec<&Entry>) = entries
        .iter()
        .filter(|entry| !entry.is_primary())
        .partition(|entry| checked_path(&entry.path, &folders).is_some());
    let fallbacks: Vec<ChainFont> = inside.iter().map(|entry| entry.chain_font()).collect();
    let primary = primary.chain_font();
    let chain = merged_len(&primary, &fallbacks);
    let prefer = Some(locale).filter(|locale| !locale.is_empty());
    let mut fonts = FontCollection::from_chain(primary, fallbacks, prefer, move |file| {
        open(file).map(FontData::new)
    })
    .map_err(|error| match error {
        TextError::BadFont => FontRefusal::BadFont,
        _ => FontRefusal::Unreadable,
    })?;
    let worker = fonts.read_in_background(notify).is_ok();
    Ok(Collected {
        fonts,
        faces: 1,
        skipped: outside.len(),
        chain,
        worker,
    })
}

/// How many fallbacks `from_chain` keeps, for the log: each file and face once, without the
/// primary's.
///
/// One too many for an entry that names no face of the primary's own file, which `from_chain` drops
/// after it resolved the face. The shell sends no such entry.
fn merged_len(primary: &ChainFont, fallbacks: &[ChainFont]) -> usize {
    let mut kept: Vec<&ChainFont> = Vec::new();
    for font in fallbacks {
        let same = |other: &&ChainFont| other.file == font.file && other.face == font.face;
        if !same(&primary) && !kept.iter().any(same) {
            kept.push(font);
        }
    }
    kept.len()
}

#[cfg(test)]
mod tests;
