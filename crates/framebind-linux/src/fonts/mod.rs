//! The system's font chain: fontconfig's sorted list for `sans-serif` and the user's language.
//!
//! GTK and Qt use the same list, so text falls back as in their apps. The paths, indexes and
//! formats fontconfig returns are checked.
//!
//! Log lines hold counts only. fontconfig itself may still print the path of a broken configuration
//! file to standard error.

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

/// The most fonts in the chain. fontconfig lists every font that adds a character, 164 of them on
/// Ubuntu 24.04 with the Noto packages. A font costs only its path and tags until text needs it.
pub(crate) const MAX_FONT_ENTRIES: usize = 256;

/// The most entries read from fontconfig's list.
const MAX_SORTED_FONTS: usize = 4096;

/// Linux's `PATH_MAX` without the NUL.
const MAX_FONT_PATH_BYTES: usize = 4095;

/// The formats the text crate reads, by their `FC_FONTFORMAT` names.
const FORMATS: [&[u8]; 2] = [b"TrueType", b"CFF"];

/// The face within the file. The bits above hold a named instance of a variable font, which is
/// ignored because the text crate sets the weight itself.
const FACE_MASK: u32 = 0xffff;

/// The languages checked for each font, by fontconfig's name and the chain's tag: the CJK
/// languages, and one for each script the text crate tells apart.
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

const NO_FONTS_LINE: &str = "start_error=NoFonts";

/// A font as fontconfig gives it, unchecked.
#[derive(Clone)]
pub(crate) struct SortedFont {
    /// Without the NUL.
    file: Vec<u8>,
    index: i32,
    /// `FC_FONTFORMAT`, or empty.
    format: Vec<u8>,
    /// The tags of [`LANGUAGES`] that the font covers.
    tags: Vec<&'static str>,
}

/// The answer of `FcFontSort`. A trait so tests can do without the library.
pub(crate) trait SortedFonts {
    fn len(&self) -> usize;
    /// `None` if the font has no file or index.
    fn font(&self, at: usize) -> Option<SortedFont>;
}

/// The primary font comes first.
struct FontList {
    fonts: Vec<ChainFont>,
    /// How many entries were left out: malformed, in another format, or past a limit.
    skipped: usize,
}

/// The tags of the languages for which `covers` is true.
fn tags_of(covers: impl Fn(&CStr) -> bool) -> Vec<&'static str> {
    LANGUAGES
        .iter()
        .filter(|(language, _)| covers(language))
        .map(|(_, tag)| *tag)
        .collect()
}

/// The usable fonts, each file and face once.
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

/// Cuts `fonts` to [`MAX_FONT_ENTRIES`] in their order. The primary and the first font of each tag
/// always stay, or the only emoji font could be cut because it sorts last.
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

/// Checks the path, the face index and the format.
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

struct Collected {
    fonts: FontCollection,
    /// The number of fallback fonts.
    chain: usize,
    /// Fonts that came before the primary but could not be opened.
    passed_over: usize,
    /// Whether the font worker runs. Without it there is only the primary font.
    worker: bool,
}

/// Builds the chain. The first font that opens is the primary. The font worker opens the others
/// when text needs them, and calls `notify` after each.
///
/// No language is passed on, because fontconfig's order reflects it already.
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

/// Builds the host's fonts and logs their counts.
///
/// # Errors The process's exit code when no font opens.
fn host_fonts<S: SortedFonts, D: Into<FontData>>(
    sorted: Option<S>,
    open: impl FnMut(&str) -> Option<D> + Clone + Send + 'static,
    log: &Log,
    notify: impl Fn() + Send + 'static,
) -> Result<FontCollection, i32> {
    let list = sorted.as_ref().map(font_list);
    // Frees fontconfig's memory before any font is opened.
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

/// The system's fonts. Frames poll for the worker's answers, so `notify` does nothing.
///
/// # Errors The process's exit code when no font opens.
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
