//! The font entries the shell passes to `framebind_host_create`, and the collection built from
//! them. The shell asks CoreText for files; Rust takes the paths as hostile input: every entry is
//! decoded strictly and its path is checked before any file is opened, and a file is mapped only
//! from the allowed font folders (the system's, and in a simulator build the runtime's).
//!
//! The entries are the primary font, then the files of CoreText's cascade list (kind fallback),
//! then one probe per script (kinds 2 to 9, [`probe_tag`]), where the shell asked CoreText for
//! the font that draws a sample character of that script. The shell tags nothing, orders nothing
//! and removes no duplicate. Here each entry becomes a [`ChainFont`] (a face by PostScript name,
//! the probe's language tag), and `FontCollection::from_chain` merges the entries that name one
//! face, so the cascade's emoji entry takes the emoji probe's tag, and orders them for the
//! user's language. A fallback file is mapped when text first needs it, on the font worker; one
//! whose path is outside the allowed folders is skipped and counted, and the primary entry that
//! fails the same check refuses the call.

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

/// The folders of the system fonts an iPhone, Mac or Mac Catalyst build allows: the system's own
/// (its `Supplemental` folder included), and the framework folder that holds PingFang (the
/// Chinese fonts), reached through the framework's `Resources` link and `Versions/A`. CoreText
/// gives a native Mac process the same paths as a Catalyst one, so the Mac needs no folder of its
/// own; `/Library/Fonts`, which an administrator can write, stays outside. A path must lie below
/// an allowed folder, as given and again once its links are resolved. The list is an argument to
/// the mapping, not chosen by the target, so the tests on the Mac exercise it. Both folders are on
/// the sealed system volume. The
/// framework folder also holds the framework's code; a file there that is not a font is refused
/// when it is parsed.
pub(crate) const ALLOWED_FONT_DIRS: &[&str] = &[
    "/System/Library/Fonts",
    "/System/Library/PrivateFrameworks/FontServices.framework",
];

/// The environment variables that name a simulator runtime's root
/// (`.../Contents/Resources/RuntimeRoot`), in the order they are read. Both names are in
/// CoreSimulator's runtime environment (`-[SimRuntime environment]`, next to `DYLD_ROOT_PATH`);
/// that an app process receives them is not checked, because no simulator runtime is installed
/// here.
const SIMULATOR_ROOT_VARS: [&str; 2] = ["SIMULATOR_ROOT", "IPHONE_SIMULATOR_ROOT"];

/// The simulator runtime's root that `lookup` names, only in a simulator build: CoreText there
/// returns font paths inside the runtime's root, not in the host's `/System/Library/Fonts`. A
/// device, Mac or Catalyst build gets `None` whatever the environment holds. `lookup` is the
/// environment, passed in so a test sets none.
pub(crate) fn simulator_root(lookup: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if !cfg!(target_env = "sim") {
        return None;
    }
    root_from_environment(lookup)
}

/// The first of [`SIMULATOR_ROOT_VARS`] that `lookup` answers with a plain root
/// ([`is_plain_root`]). A name whose value is not one is passed over, so a bad `SIMULATOR_ROOT`
/// falls through to `IPHONE_SIMULATOR_ROOT`. Not gated by the target, so a test on the Mac runs
/// the order.
fn root_from_environment(lookup: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    SIMULATOR_ROOT_VARS.iter().find_map(|name| {
        lookup(name)
            .map(PathBuf::from)
            .filter(|root| is_plain_root(root))
    })
}

/// The folders a font file may be mapped from: [`ALLOWED_FONT_DIRS`] and, with a simulator
/// `root`, each of them again below the runtime's root (the fonts folder, and the framework
/// folder where PingFang lives), as the root is written and as its links resolve (the mapping
/// compares the resolved path). A root that is not a plain root ([`is_plain_root`]) adds
/// nothing.
///
/// The root comes from the environment and is trusted to be the runtime's read-only root.
/// [`MappedFile::open_in`] asks for folders the process cannot write: a root in a writable
/// folder breaks that, and the gap between the check and the open (`O_NOFOLLOW` covers only the
/// last component) stays open for such a folder. This is accepted because the root is read only
/// in a simulator build, where the user who sets the environment controls the process.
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

/// Whether `root` is UTF-8, absolute, is not `/`, and holds normal components only (no `..`, no
/// `.`).
fn is_plain_root(root: &Path) -> bool {
    if root.to_str().is_none() {
        return false;
    }
    let mut parts = root.components();
    parts.next() == Some(Component::RootDir)
        && parts.clone().next().is_some()
        && parts.all(|part| matches!(part, Component::Normal(_)))
}

/// The longest path in an entry, in bytes: Darwin's `PATH_MAX`.
pub(crate) const MAX_FONT_PATH_BYTES: usize = 1024;

/// The longest PostScript name in an entry, in bytes: twice the 63 bytes a PostScript name has.
/// An entry with a longer one is refused.
pub(crate) const MAX_POSTSCRIPT_NAME_BYTES: usize = 128;

/// The longest locale tag taken, in bytes: a BCP 47 tag is short.
pub(crate) const MAX_LOCALE_BYTES: usize = 64;

/// `FramebindFontEntry`, as `framebind_host.h` declares it.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FontEntry {
    pub(crate) path: *const u8,
    pub(crate) path_len: usize,
    pub(crate) postscript_name: *const u8,
    pub(crate) postscript_name_len: usize,
    pub(crate) kind: i32,
}

/// What [`collection`] built.
pub(crate) struct Collected {
    pub(crate) fonts: FontCollection,
    /// The faces mapped at once: the primary's.
    pub(crate) faces: usize,
    /// The fallback entries left out for a path outside the allowed folders.
    pub(crate) skipped: usize,
    /// The fallback slots after duplicates merged: the faces read when text first needs them.
    pub(crate) chain: usize,
    /// False when the thread that reads them cannot start, so no fallback font ever draws.
    pub(crate) worker: bool,
}

/// Why the fonts are refused: each is one fixed line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FontRefusal {
    /// More than `MAX_FONT_ENTRIES` entries.
    TooManyEntries,
    /// An entry the host will not read: a bad pointer, length, kind or text, or a primary path
    /// outside the allowed folders.
    BadEntry,
    /// Not exactly one primary entry.
    PrimaryCount,
    /// The primary file does not open, is empty or is too large, or its PostScript name names no
    /// face of it.
    Unreadable,
    /// The primary file is not a usable font.
    BadFont,
}

impl FontRefusal {
    /// The fixed error line the host logs.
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

/// The language tag of a probe kind (the closed set 2 to 9), and `None` for the primary
/// and the cascade's entries and for any number that is no kind. The tags are what
/// `framebind-text` reads to steer a script to its font and to order Han by the user's language;
/// a bare `th` or `hi` would steer nothing.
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

/// An entry decoded: the path and PostScript name as text (the name is empty for none), and the
/// kind, which is one of the known codes.
///
/// `Debug` prints the kind and the lengths of the path and the name, never the text.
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

    /// The face the entry names: by PostScript name, else the file's first face.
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

/// The bytes at `ptr` for `len` bytes, or `None` for a null pointer with a length, or a length
/// above `max`. `Some(&[])` for a length of 0, whatever the pointer: nothing is read.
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
    // SAFETY: not null, at most `max` bytes, and readable for `'a` by the caller's duty.
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// The locale tag the shell passed: UTF-8 of at most [`MAX_LOCALE_BYTES`] bytes, empty for none.
/// It orders the chain: the entries of its language come first.
///
/// # Safety
/// `locale` is null (only with `len` of 0) or points to `len` bytes readable for the call.
pub(crate) unsafe fn read_locale<'a>(locale: *const u8, len: usize) -> Option<&'a str> {
    // SAFETY: the caller's duty.
    let bytes = unsafe { bytes_at(locale, len, MAX_LOCALE_BYTES) }?;
    std::str::from_utf8(bytes).ok()
}

/// One entry, decoded strictly: a known kind (0 to 9), a non-empty UTF-8 path without NUL, and a
/// PostScript name that is UTF-8 or empty.
///
/// # Safety
/// The entry's pointers satisfy [`bytes_at`]'s duty for their lengths.
unsafe fn decode(entry: &FontEntry) -> Option<Entry> {
    if !(FONT_PRIMARY..=FONT_PROBE_EMOJI).contains(&entry.kind) {
        return None;
    }
    // SAFETY: the caller's duty, for the path and for the name.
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

/// The entries the shell passed, decoded. `fonts` may be null only for `n` of 0.
///
/// # Safety
/// `fonts` is null, or points to `n` entries that are readable for the call, and the pointers in
/// each entry satisfy [`bytes_at`]'s duty for their lengths.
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
    // SAFETY: not null, aligned, and `n` entries readable for the call by the caller's duty.
    let entries = unsafe { std::slice::from_raw_parts(fonts, n) };
    entries
        .iter()
        // SAFETY: the caller's duty, for each entry.
        .map(|entry| unsafe { decode(entry) }.ok_or(FontRefusal::BadEntry))
        .collect()
}

/// `path` as a `Path`, when it lies below one of `folders` as given: absolute, with no `..`.
/// A link that leads into the folder from elsewhere is refused here, before any open; one inside
/// the folder that leads out is refused by the mapping, which resolves it.
pub(crate) fn checked_path<'a>(path: &'a str, folders: &[&str]) -> Option<&'a Path> {
    let path = Path::new(path);
    under_folders(path, folders).then_some(path)
}

/// `file` mapped read-only, when it lies below one of `folders` as given and once its links are
/// resolved, and is at most [`MAX_MAPPED_FONT_BYTES`] long. Every file of the chain, the primary
/// included, comes through here, so both checks are made again at each open: `open_in` resolves
/// the links, and the as-given check is ours (it refuses a link from outside that leads in).
/// `folders` are [`allowed_font_dirs`]'s; the tests add folders of their own, whose files nothing
/// changes while they are mapped.
pub(crate) fn open_mapped_font(file: &str, folders: &[String]) -> Option<MappedFile> {
    let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    let path = checked_path(file, &folders)?;
    // SAFETY: `folders` are the system volume's (see above), which is sealed and mounted read-only,
    // so nothing changes a font there while the system runs. A simulator build adds the runtime's
    // folders, an image mounted read-only, where the user who names another root controls the
    // process anyway (`allowed_font_dirs`).
    unsafe { MappedFile::open_in(path, MAX_MAPPED_FONT_BYTES, &folders) }
}

/// The font collection for `entries`, from the folders of this process: a simulator build adds
/// the runtime's root from the environment. `locale` is the user's first language, or empty.
pub(crate) fn collection(entries: &[Entry], locale: &str) -> Result<Collected, FontRefusal> {
    let root = simulator_root(|name| std::env::var_os(name));
    collection_in(entries, &allowed_font_dirs(root.as_deref()), locale)
}

/// [`collection_with`] over [`open_mapped_font`].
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

/// The font collection for `entries`, mapping each file through `open`. Every path is checked
/// first against `folders` (the primary's failing is a refusal, a fallback's is a skip); then the
/// primary file is mapped, and the others only when text needs them, on the collection's worker,
/// which calls `notify` (on that thread) after each answer. The host passes a no-op: its frames
/// poll for the answer while one is owed.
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

/// How many slots `from_chain` keeps for `fallbacks`: each file and face once, as the entries
/// name them, and none whose file and face are the primary's as named. Counted here because the
/// collection does not say; the chain tests read the real merge through the loader.
///
/// It reads one high for an entry that names no face of the primary's own file while the primary
/// has a PostScript name: `from_chain` also drops that entry, as it means the primary's resolved
/// face when that is face 0, and this count does not resolve faces. The shell never sends such
/// an entry (the cascade and the probes carry names), so the line is exact for it.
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
