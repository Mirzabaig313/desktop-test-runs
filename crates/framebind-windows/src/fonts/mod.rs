//! The system's fonts as a font chain.
//!
//! DirectWrite has no list of fallback fonts and answers for one text at a time. The chain is built
//! from its answers to [`PROBES`], one character per script, after the interface's font.
//!
//! What DirectWrite returns is not trusted: [`chain_font`] checks it. Log lines hold counts, never
//! a path or a font's name.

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

/// The most fonts in the chain, with the primary.
pub(crate) const MAX_FONT_ENTRIES: usize = 64;

const _: () = assert!(
    PROBES.len() < MAX_FONT_ENTRIES,
    "a font for each probe, and the primary"
);

/// The longest path Windows has, without its NUL.
pub(crate) const MAX_FONT_PATH_UNITS: usize = 32_766;

/// `LOCALE_NAME_MAX_LENGTH`, which counts the NUL.
pub(crate) const MAX_LANGUAGE_UNITS: usize = 85;

/// The `DWRITE_FONT_FACE_TYPE` values the text crate reads: CFF, TrueType, and a collection of
/// either.
const KINDS: [i32; 3] = [0, 1, 2];

const NO_FONTS_LINE: &str = "start_error=NoFonts";

/// One character that DirectWrite is asked for a font for.
struct Probe {
    sample: &'static str,
    /// Chooses between the Chinese and the Japanese font for a character both have.
    language: &'static str,
    /// The language tag the font gets in the chain. A font without one is still found, by going
    /// through the chain in order.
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

/// In the chain's order. A character that several fonts have is drawn with the first, so symbols
/// and emoji come last.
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
    // Outside the Basic Multilingual Plane.
    untagged("\u{20000}", "zh-CN"),
    untagged("→", "en-US"),
    untagged("∑", "en-US"),
    tagged("😀", "en-US", "und-Zsye"),
];

/// A font as DirectWrite names it, not checked. `Debug` prints the path's length only.
#[derive(Clone)]
pub(crate) struct SystemFont {
    /// UTF-16 without a NUL. Empty when the font has no file on this machine.
    pub(crate) file: Vec<u16>,
    /// The face's index in the file.
    pub(crate) face: u32,
    /// A `DWRITE_FONT_FACE_TYPE`.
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

pub(crate) trait FontSource {
    /// The interface's font, or else any that draws Latin text.
    fn primary(&self) -> Option<SystemFont>;
    /// The font Windows draws `sample` with in a text of `language`.
    fn fallback(&self, sample: &str, language: &str) -> Option<SystemFont>;
    /// The user's language as Windows names it, without a NUL.
    fn user_language(&self) -> Vec<u16>;
    /// Whether the drive with this letter (`b'A'` to `b'Z'`) is a fixed disk of this machine.
    fn is_local_drive(&self, letter: u8) -> bool;
}

/// The first font is the primary.
struct FontList {
    fonts: Vec<ChainFont>,
    /// Fonts that [`chain_font`] refused.
    skipped: usize,
    /// Its fonts come before the other fallbacks.
    language: Option<String>,
}

/// The primary font and the probes' fonts. Each file and face is there once, with every tag it was
/// found for.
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

/// Checks a font. Its path has to start at a drive letter, which rules out network shares and
/// devices, and the drive has to be a local disk, which rules out mapped network drives.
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

/// The language tag, or `None` when it is empty, too long, or not made of ASCII letters, digits and
/// hyphens.
fn language_tag(units: &[u16]) -> Option<String> {
    if units.is_empty() || units.len() > MAX_LANGUAGE_UNITS {
        return None;
    }
    decode_utf16(units).filter(|tag| {
        tag.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

struct Collected {
    fonts: FontCollection,
    /// The number of fallback fonts.
    chain: usize,
    /// Fonts that did not open when they were tried as the primary.
    passed_over: usize,
    /// Whether a worker reads the fallbacks. Without it there is only the primary.
    worker: bool,
}

/// The first font that opens is the primary, and the ones after it are the fallbacks. `notify` runs
/// on the worker after each answer.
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

/// Builds the chain, opening each file with `open`, and logs what it found.
///
/// # Errors
/// The exit code when no font opens.
fn host_fonts<S: FontSource, D: Into<FontData>>(
    source: Option<S>,
    open: impl FnMut(&str) -> Option<D> + Clone + Send + 'static,
    log: &Log,
    notify: impl Fn() + Send + 'static,
) -> Result<FontCollection, i32> {
    let list = source.as_ref().map(font_list);
    // Releases DirectWrite's objects before any font file is opened.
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

/// The system's fonts. Frames poll for the worker's answers, so nothing is notified.
///
/// # Errors
/// The exit code when the system gives no font.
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
