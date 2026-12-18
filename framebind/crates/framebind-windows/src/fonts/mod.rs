//! The system's fonts on Windows, as a font chain (desktop spec §11.2).
//!
//! DirectWrite has no list of fallback fonts: it answers for one piece of text at a time. So the
//! chain is built from its answers to [`PROBES`], one character of each script, which are the
//! fonts every Windows app falls back to. The primary is the interface's font, Segoe UI. Each font
//! is there once, with the language of every probe it answered, and the fonts of the user's own
//! language come first.
//!
//! What DirectWrite returns is outside input ([`chain_font`] checks every path, its drive, index
//! and kind), and it comes through [`FontSource`], so everything here but [`system_fonts`] runs on
//! any machine:
//!
//! - `direct_write` calls DirectWrite and holds its answers; `probe_text` is the text it reads.
//! - `files` opens a font file: mapped when it is in the fonts folder and only administrators can
//!   change it, else read.
//!
//! The log lines, the start-up error and the way past a font that does not open are the Linux
//! host's. The lines hold counts only, never a path or a font's name.

use std::fmt;

use framebind_host::app_config::START_REFUSED_EXIT_CODE;
use framebind_host::host::Log;
use framebind_host::utf16::decode_utf16;
use framebind_text::{ChainFont, FaceName, FontCollection, FontData, MAX_COLLECTION_FACES};

#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "DirectWrite's calls")]
mod direct_write;
#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "the call that names Windows' own folder")]
mod files;
#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "the COM object DirectWrite reads a probe from")]
mod probe_text;

/// The most fonts of the chain, the primary among them, as many as the Apple host's. The probes
/// keep it by their number.
pub(crate) const MAX_FONT_ENTRIES: usize = 64;

const _: () = assert!(
    PROBES.len() < MAX_FONT_ENTRIES,
    "a font for each probe, and the primary"
);

/// The longest font file path taken, in UTF-16 units: the longest path Windows has, less its
/// NUL.
pub(crate) const MAX_FONT_PATH_UNITS: usize = 32_766;

/// The longest language tag taken, in UTF-16 units: `LOCALE_NAME_MAX_LENGTH`, which counts a NUL.
pub(crate) const MAX_LANGUAGE_UNITS: usize = 85;

/// The kinds of font file the text crate reads, as `DWRITE_FONT_FACE_TYPE` has them: CFF,
/// TrueType and a collection of either.
const KINDS: [i32; 3] = [0, 1, 2];

/// No DirectWrite, or no font that opens: the host has no fonts to build the app with.
const NO_FONTS_LINE: &str = "start_error=NoFonts";

/// One character DirectWrite is asked a font for.
struct Probe {
    sample: &'static str,
    /// The language the text is said to be in, which chooses between the Chinese and the Japanese
    /// font for a character both have.
    language: &'static str,
    /// The tag the font takes: the CJK languages, and one language for each script the text crate
    /// steers by, as on Linux. A font with none is found by the plain look through the chain.
    tag: Option<&'static str>,
}

const fn tagged(sample: &'static str, language: &'static str, tag: &'static str) -> Probe {
    Probe {
        sample,
        language,
        tag: Some(tag),
    }
}

const fn untagged(sample: &'static str, language: &'static str) -> Probe {
    Probe {
        sample,
        language,
        tag: None,
    }
}

/// The probes, in the chain's order: a character that several fonts have is drawn with the first
/// of them, so the fonts of one script come before the symbols and the emoji font last.
const PROBES: [Probe; 37] = [
    tagged("あ", "ja-JP", "ja"),
    tagged("한", "ko-KR", "ko"),
    tagged("们", "zh-CN", "zh-Hans"),
    tagged("們", "zh-TW", "zh-Hant"),
    tagged("們", "zh-HK", "zh-Hant-HK"),
    tagged("α", "el-GR", "el-Grek"),
    tagged("д", "ru-RU", "ru-Cyrl"),
    tagged("ա", "hy-AM", "hy-Armn"),
    tagged("א", "he-IL", "he-Hebr"),
    tagged("ع", "ar-SA", "ar-Arab"),
    tagged("अ", "hi-IN", "hi-Deva"),
    tagged("অ", "bn-BD", "bn-Beng"),
    tagged("ก", "th-TH", "th-Thai"),
    untagged("ა", "ka-GE"),
    untagged("ਅ", "pa-IN"),
    untagged("અ", "gu-IN"),
    untagged("ଅ", "or-IN"),
    untagged("அ", "ta-IN"),
    untagged("అ", "te-IN"),
    untagged("ಅ", "kn-IN"),
    untagged("അ", "ml-IN"),
    untagged("අ", "si-LK"),
    untagged("ກ", "lo-LA"),
    untagged("ក", "km-KH"),
    untagged("က", "my-MM"),
    untagged("ཀ", "bo-CN"),
    untagged("አ", "am-ET"),
    untagged("Ꭰ", "chr-Cher-US"),
    untagged("ᐁ", "iu-Cans-CA"),
    untagged("ᠠ", "mn-Mong-CN"),
    untagged("ꀀ", "ii-CN"),
    untagged("ܐ", "syr-SY"),
    untagged("ހ", "dv-MV"),
    // A rare Chinese character, past the first 65,536.
    untagged("\u{20000}", "zh-CN"),
    untagged("→", "en-US"),
    untagged("∑", "en-US"),
    tagged("😀", "en-US", "und-Zsye"),
];

/// A font as DirectWrite names it, copied out and not checked.
///
/// `Debug` prints the length of the path.
#[derive(Clone)]
pub(crate) struct SystemFont {
    /// The path's units, without the NUL; empty when the font is in no file of this machine.
    pub(crate) file: Vec<u16>,
    /// The face's index in the file.
    pub(crate) face: u32,
    /// `DWRITE_FONT_FACE_TYPE`.
    pub(crate) kind: i32,
}

impl fmt::Debug for SystemFont {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SystemFont")
            .field("file_len", &self.file.len())
            .field("face", &self.face)
            .field("kind", &self.kind)
            .finish()
    }
}

/// DirectWrite's answers, and the kind of a drive of this machine.
pub(crate) trait FontSource {
    /// The interface's font, or any that draws Latin text; `None` when Windows has neither.
    fn primary(&self) -> Option<SystemFont>;
    /// The font Windows draws `sample` with in a text of `language`, or `None` when no font of
    /// the machine has it.
    fn fallback(&self, sample: &str, language: &str) -> Option<SystemFont>;
    /// The user's language, as Windows names it, without the NUL.
    fn user_language(&self) -> Vec<u16>;
    /// Whether the drive of this letter (`b'A'` to `b'Z'`) is a disk of this machine: a network
    /// drive's files come from another machine, and a removable one can be swapped.
    fn is_local_drive(&self, letter: u8) -> bool;
}

/// The fonts of the chain in order, the first the primary.
struct FontList {
    fonts: Vec<ChainFont>,
    /// The fonts DirectWrite named and [`chain_font`] refused.
    skipped: usize,
    /// The user's language, whose fonts come first.
    language: Option<String>,
}

/// The usable fonts of `source`: the primary and each probe's, each file and face once with every
/// tag it was found for.
fn font_list(source: &impl FontSource) -> FontList {
    let mut fonts: Vec<ChainFont> = Vec::new();
    let mut skipped = 0;
    let primary = source.primary().map(|font| (font, None));
    let fallbacks = PROBES.iter().filter_map(|probe| {
        let font = source.fallback(probe.sample, probe.language)?;
        Some((font, probe.tag))
    });
    for (font, tag) in primary.into_iter().chain(fallbacks) {
        let Some(font) = chain_font(font, tag, source) else {
            skipped += 1;
            continue;
        };
        let is_same = |kept: &&mut ChainFont| kept.file == font.file && kept.face == font.face;
        match fonts.iter_mut().find(is_same) {
            Some(kept) => kept.langs.extend(font.langs),
            None => fonts.push(font),
        }
    }
    FontList {
        fonts,
        skipped,
        language: language_tag(&source.user_language()),
    }
}

/// `font` checked: a UTF-16 path of at most [`MAX_FONT_PATH_UNITS`], with no NUL, that starts at
/// the root of a drive letter (so no share of another machine and no device) whose drive `source`
/// says is a disk of this machine (so no mapped network drive), a face index a collection can
/// hold, and a kind the text crate reads.
fn chain_font(font: SystemFont, tag: Option<&str>, source: &impl FontSource) -> Option<ChainFont> {
    if font.file.len() > MAX_FONT_PATH_UNITS {
        return None;
    }
    let file = decode_utf16(&font.file)?;
    let drive = match file.as_bytes() {
        [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic() => drive.to_ascii_uppercase(),
        _ => return None,
    };
    if file.contains('\0') || !source.is_local_drive(drive) {
        return None;
    }
    if font.face >= MAX_COLLECTION_FACES || !KINDS.contains(&font.kind) {
        return None;
    }
    let tags = tag.map(str::to_owned).into_iter().collect();
    Some(ChainFont::new(file, FaceName::Index(font.face), tags))
}

/// The user's language from Windows' name of it, or `None` for one that is empty, too long, or
/// holds anything but ASCII letters, digits and hyphens: the chain then keeps the probes' order.
fn language_tag(units: &[u16]) -> Option<String> {
    if units.is_empty() || units.len() > MAX_LANGUAGE_UNITS {
        return None;
    }
    decode_utf16(units).filter(|tag| {
        tag.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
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
/// those of `language` before the others, which the font worker opens when text needs them.
/// `notify` runs on the worker after each answer. `None` when no font opens.
fn collect<D: Into<FontData>>(
    fonts: Vec<ChainFont>,
    language: Option<&str>,
    open: impl FnMut(&str) -> Option<D> + Clone + Send + 'static,
    notify: impl Fn() + Send + 'static,
) -> Option<Collected> {
    let mut rest = fonts.into_iter();
    let mut passed_over = 0;
    while let Some(primary) = rest.next() {
        let fallbacks: Vec<ChainFont> = rest.clone().collect();
        let chain = fallbacks.len();
        let Ok(mut fonts) = FontCollection::from_chain(primary, fallbacks, language, open.clone())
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

/// The host's fonts from DirectWrite's answers (`None`: there is no DirectWrite), with each file
/// opened by `open`; logs `fonts=1` (the primary, loaded now), `fonts_chain=<n>` and, when a font
/// was left out, `fonts_skipped=<n>`.
///
/// # Errors
/// The start-up error's exit code, after its line, when no font opens.
fn host_fonts<S: FontSource, D: Into<FontData>>(
    source: Option<S>,
    open: impl FnMut(&str) -> Option<D> + Clone + Send + 'static,
    log: &Log,
    notify: impl Fn() + Send + 'static,
) -> Result<FontCollection, i32> {
    let list = source.as_ref().map(font_list);
    // DirectWrite's objects go before any font file is opened.
    drop(source);
    let found = list.and_then(|list| {
        let collected = collect(list.fonts, list.language.as_deref(), open, notify)?;
        Some((collected, list.skipped))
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

/// The system's fonts, through DirectWrite. The frames poll for the worker's answers while one is
/// owed, so nothing is notified.
///
/// # Errors
/// The start-up error's exit code, after its line, when the system gives no font.
#[cfg(target_os = "windows")]
pub(crate) fn system_fonts(log: &Log) -> Result<FontCollection, i32> {
    let folders = files::font_folders(log);
    host_fonts(
        direct_write::DirectWrite::open(log),
        move |file| files::open_font(file, &folders),
        log,
        || {},
    )
}

#[cfg(test)]
mod tests;
