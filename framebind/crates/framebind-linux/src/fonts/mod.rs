//! The system's fonts on Linux: fontconfig's sorted list for `sans-serif` and the user's
//! language, as a font chain (desktop spec §11.3).
//!
//! The list is the one GTK and Qt apps get, so the app's text falls back as theirs does, and its
//! order is kept: fontconfig has ranked the user's language already. What fontconfig returns
//! is outside input ([`font_list`] checks every path, index and format), and it comes through
//! [`SortedFonts`], so everything here but [`system_fonts`] runs on any machine:
//!
//! - `fontconfig` calls `libfontconfig` and holds its answer.
//! - `files` opens a font file: mapped when it is root's, below a folder only root can change,
//!   else read.
//!
//! The host's log lines hold counts only, never a path or a family name. fontconfig writes lines of
//! its own to standard error, past the host's log: for a configuration file it cannot read or
//! parse, with that file's path.

use std::ffi::CStr;

use framebind_host::app_config::START_REFUSED_EXIT_CODE;
use framebind_host::host::Log;
use framebind_text::{ChainFont, FaceName, FontCollection, FontData, MAX_COLLECTION_FACES};

#[cfg(unix)]
mod files;
#[cfg(any(target_os = "linux", all(test, unix)))]
#[expect(
    unsafe_code,
    reason = "libfontconfig's C calls and the dlopen that finds them"
)]
mod fontconfig;

/// The most fonts the chain takes from fontconfig's list, the primary font included; the rest
/// are left out and counted (`fonts_skipped=<n>`), never the first font of a language of
/// [`LANGUAGES`] ([`within_bound`]).
///
/// It is larger than the Apple host's `framebind_apple::MAX_FONT_ENTRIES` (64), because the lists
/// differ. CoreText answers with a short cascade chosen for the user's languages; fontconfig gives
/// every installed font that adds a character, and Noto has a font for each script: Ubuntu 24.04
/// with Noto's core, CJK and emoji packages gives 164. A font of the chain that no text has needed
/// costs its path and tags, as its file is not opened.
pub(crate) const MAX_FONT_ENTRIES: usize = 256;

/// The most entries of fontconfig's list read to choose the chain from, so a broken count does not
/// keep the start busy; the rest are left out and counted (`fonts_skipped=<n>`).
const MAX_SORTED_FONTS: usize = 4096;

/// The longest font file path taken, in bytes: Linux's `PATH_MAX`, which counts the NUL, less
/// that NUL.
const MAX_FONT_PATH_BYTES: usize = 4095;

/// The font formats the text crate reads, as fontconfig names them (`FC_FONTFORMAT`).
const FORMATS: [&[u8]; 2] = [b"TrueType", b"CFF"];

/// The bits of fontconfig's `index` that hold the face of the file; the bits above hold a
/// variable font's named instance, which the chain does not tell apart (the text crate sets the
/// weight itself).
const FACE_MASK: u32 = 0xffff;

/// The languages looked for in each font, as fontconfig names them, and the tag the chain takes
/// for each: the CJK languages, and one language for each script the text crate steers by.
const LANGUAGES: [(&CStr, &str); 14] = [
    (c"ja", "ja"),
    (c"ko", "ko"),
    (c"zh-cn", "zh-Hans"),
    (c"zh-tw", "zh-Hant"),
    (c"zh-hk", "zh-Hant-HK"),
    (c"el", "el-Grek"),
    (c"ru", "ru-Cyrl"),
    (c"hy", "hy-Armn"),
    (c"he", "he-Hebr"),
    (c"ar", "ar-Arab"),
    (c"hi", "hi-Deva"),
    (c"bn", "bn-Beng"),
    (c"th", "th-Thai"),
    (c"und-zsye", "und-Zsye"),
];

/// No font source, or none that gives a font: the host has no fonts to build the app with.
const NO_FONTS_LINE: &str = "start_error=NoFonts";

/// One font of the sorted list, copied out as fontconfig gives it and not checked.
#[derive(Clone)]
pub(crate) struct SortedFont {
    /// The path's bytes, without the NUL.
    file: Vec<u8>,
    index: i32,
    /// `FC_FONTFORMAT`'s bytes; empty when it has none.
    format: Vec<u8>,
    /// The tags of [`LANGUAGES`] the font covers ([`tags_of`]).
    tags: Vec<&'static str>,
}

/// An answer of `FcFontSort`: the fonts in order.
pub(crate) trait SortedFonts {
    fn len(&self) -> usize;
    /// The font at `at` (below [`SortedFonts::len`]), or `None` when it has no file or index.
    fn font(&self, at: usize) -> Option<SortedFont>;
}

/// The fonts of the chain in fontconfig's order, the first the primary.
struct FontList {
    fonts: Vec<ChainFont>,
    /// The entries left out: malformed, in a format the text crate does not read, or past
    /// [`MAX_FONT_ENTRIES`] or [`MAX_SORTED_FONTS`].
    skipped: usize,
}

/// The tags of [`LANGUAGES`] for a font, given whether it covers each language.
fn tags_of(covers: impl Fn(&CStr) -> bool) -> Vec<&'static str> {
    LANGUAGES
        .iter()
        .filter(|(language, _)| covers(language))
        .map(|(_, tag)| *tag)
        .collect()
}

/// The usable fonts of `sorted`'s first [`MAX_SORTED_FONTS`], at most [`MAX_FONT_ENTRIES`], each
/// file and face once.
fn font_list(sorted: &impl SortedFonts) -> FontList {
    let mut fonts: Vec<ChainFont> = Vec::new();
    let read = sorted.len().min(MAX_SORTED_FONTS);
    let mut skipped = sorted.len() - read;
    for at in 0..read {
        let Some(font) = sorted.font(at).and_then(chain_font) else {
            skipped += 1;
            continue;
        };
        let is_kept = |kept: &ChainFont| kept.file == font.file && kept.face == font.face;
        if !fonts.iter().any(is_kept) {
            fonts.push(font);
        }
    }
    let usable = fonts.len();
    let fonts = within_bound(fonts);
    skipped += usable - fonts.len();
    FontList { fonts, skipped }
}

/// `fonts` cut to [`MAX_FONT_ENTRIES`], in their order: the primary and the first font of each
/// tag stay wherever they are, and the other places go to the fonts that come first. A machine
/// with more fonts than the bound can have them all sorted before the only emoji font.
fn within_bound(fonts: Vec<ChainFont>) -> Vec<ChainFont> {
    const { assert!(LANGUAGES.len() < MAX_FONT_ENTRIES) };
    if fonts.len() <= MAX_FONT_ENTRIES {
        return fonts;
    }
    let mut needed = vec![0];
    for (_, tag) in LANGUAGES {
        let first = fonts
            .iter()
            .position(|font| font.langs.iter().any(|lang| lang == tag));
        needed.extend(first.filter(|at| !needed.contains(at)));
    }
    let mut places = MAX_FONT_ENTRIES - needed.len();
    let mut kept = Vec::with_capacity(MAX_FONT_ENTRIES);
    for (at, font) in fonts.into_iter().enumerate() {
        if needed.contains(&at) {
            kept.push(font);
        } else if places > 0 {
            places -= 1;
            kept.push(font);
        }
    }
    kept
}

/// `font` checked: an absolute UTF-8 path of at most [`MAX_FONT_PATH_BYTES`] with no NUL, a face
/// index a collection can hold, and a format the text crate reads.
fn chain_font(font: SortedFont) -> Option<ChainFont> {
    if font.file.len() > MAX_FONT_PATH_BYTES || font.file.contains(&0) {
        return None;
    }
    let file = String::from_utf8(font.file)
        .ok()
        .filter(|file| file.starts_with('/'))?;
    let face = u32::try_from(font.index).ok()? & FACE_MASK;
    if face >= MAX_COLLECTION_FACES || !FORMATS.contains(&font.format.as_slice()) {
        return None;
    }
    let tags = font.tags.into_iter().map(str::to_owned).collect();
    Some(ChainFont::new(file, FaceName::Index(face), tags))
}

/// The host's fonts: the chain built, and what its log lines say of it.
struct Collected {
    fonts: FontCollection,
    /// The fallback fonts of the chain.
    chain: usize,
    /// The fonts passed over for the primary: their file could not be opened or read as a font.
    passed_over: usize,
    /// Whether the fallbacks are read on a worker: without it the host has the primary font only.
    worker: bool,
}

/// The chain of `fonts`: the first that opens is the primary, the ones after it the fallbacks,
/// which the font worker opens when text needs them. `notify` runs on the worker after each
/// answer. `None` when no font opens.
///
/// No language is given to the chain: fontconfig's order has it already.
fn collect<D: Into<FontData>>(
    fonts: Vec<ChainFont>,
    open: impl FnMut(&str) -> Option<D> + Clone + Send + 'static,
    notify: impl Fn() + Send + 'static,
) -> Option<Collected> {
    let mut rest = fonts.into_iter();
    let mut passed_over = 0;
    while let Some(primary) = rest.next() {
        let fallbacks: Vec<ChainFont> = rest.clone().collect();
        let chain = fallbacks.len();
        let Ok(mut fonts) = FontCollection::from_chain(primary, fallbacks, None, open.clone())
        else {
            passed_over += 1;
            continue;
        };
        let worker = fonts.read_in_background(notify).is_ok();
        return Some(Collected {
            fonts,
            chain,
            passed_over,
            worker,
        });
    }
    None
}

/// The host's fonts from fontconfig's answer (`None`: the library is missing or gave none), with
/// each file opened by `open`; logs `fonts=1` (the primary, loaded now), `fonts_chain=<n>` and,
/// when an entry was left out, `fonts_skipped=<n>`.
///
/// # Errors
/// The start-up error's exit code, after its line, when no font opens.
fn host_fonts<S: SortedFonts, D: Into<FontData>>(
    sorted: Option<S>,
    open: impl FnMut(&str) -> Option<D> + Clone + Send + 'static,
    log: &Log,
    notify: impl Fn() + Send + 'static,
) -> Result<FontCollection, i32> {
    let list = sorted.as_ref().map(font_list);
    // fontconfig's memory goes before any font file is opened.
    drop(sorted);
    let found = list.and_then(|list| {
        let skipped = list.skipped;
        collect(list.fonts, open, notify).map(|collected| (collected, skipped))
    });
    let Some((collected, skipped)) = found else {
        log(NO_FONTS_LINE);
        return Err(START_REFUSED_EXIT_CODE);
    };
    log("fonts=1");
    log(&format!("fonts_chain={}", collected.chain));
    let skipped = skipped + collected.passed_over;
    if skipped > 0 {
        log(&format!("fonts_skipped={skipped}"));
    }
    if !collected.worker {
        log("warning=FontWorkerUnavailable");
    }
    Ok(collected.fonts)
}

/// The system's fonts, through `libfontconfig`. The frames poll for the worker's answers while
/// one is owed, so nothing is notified.
///
/// # Errors
/// The start-up error's exit code, after its line, when the system gives no font.
#[cfg(target_os = "linux")]
pub(crate) fn system_fonts(log: &Log) -> Result<FontCollection, i32> {
    let folders = files::mappable_folders(&files::FOLDERS, &files::SystemFolders, log);
    host_fonts(
        fontconfig::sorted_fonts(),
        move |file| files::open_font(file, &folders),
        log,
        || {},
    )
}

#[cfg(test)]
mod tests;
