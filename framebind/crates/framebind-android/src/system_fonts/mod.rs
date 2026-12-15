//! The system fonts: Android's `/system/etc/fonts.xml` and the font files it names, which
//! live in `/system/fonts` (spec §4.3: the APK carries no font files).
//!
//! `fonts.xml` is read here and passed to `framebind-text` as data, with a loader that only opens
//! plain file names inside the fonts directory: a name from the file can never reach another
//! directory.
//!
//! Font files on the read-only system partitions are mapped, not read: their bytes stay pages
//! of the file (see [`framebind_host::mapped_file`]). Any other file, and one that cannot be mapped, is
//! read into memory, within the same size cap.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use framebind_text::{Font, FontCollection, FontData, TextError};

use framebind_host::mapped_file::{MAX_FONT_BYTES, map_font};

pub const FONTS_XML: &str = "/system/etc/fonts.xml";
pub const FONTS_DIR: &str = "/system/fonts";

/// Android 15's `fonts.xml` is about 90 KB.
const MAX_XML_BYTES: u64 = 1 << 20;
/// The longest font file name `fonts.xml` may give, the usual file-system limit; a longer
/// name is refused and its font is not loaded.
const MAX_FONT_FILE_NAME_BYTES: usize = 255;
/// The longest system locale tag taken as the font list's preferred language; a longer tag
/// is ignored, as an unknown locale is.
const MAX_LOCALE_TAG_BYTES: usize = 64;

/// Whether the system locale's tag from Java is used to order the fallback fonts: a BCP 47
/// tag is short ASCII, so an empty, undetermined (`und`) or non-ASCII tag is not, nor one
/// longer than [`MAX_LOCALE_TAG_BYTES`].
pub(crate) fn is_usable_locale_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= MAX_LOCALE_TAG_BYTES && tag.is_ascii() && tag != "und"
}

/// Where the fonts came from, for the log.
#[derive(Debug, PartialEq, Eq)]
pub enum FontSource {
    /// The fallback chain from `fonts.xml`.
    System,
    /// The primary font of `fonts.xml` only: its fallbacks were to be read on a worker
    /// thread, which could not be started.
    NoWorker,
    /// Only the font Kotlin named, because `fonts.xml` could not be used.
    Single(FontsXmlProblem),
}

#[derive(Debug, PartialEq, Eq)]
pub enum FontsXmlProblem {
    /// Missing, unreadable, too large or not UTF-8.
    Unreadable,
    /// Read, but `framebind-text` refused it (malformed, or its default font would not load).
    Refused,
}

impl FontSource {
    pub fn log_line(&self) -> &'static str {
        match self {
            FontSource::System => "fonts=system",
            FontSource::NoWorker => "fonts=system fallback=none reason=NoWorkerThread",
            FontSource::Single(FontsXmlProblem::Unreadable) => "fonts=single reason=NoFontsXml",
            FontSource::Single(FontsXmlProblem::Refused) => "fonts=single reason=BadFontsXml",
        }
    }
}

/// The font chain from `xml_path`, with font files from `dir`, else `single()` alone.
/// `prefer_lang` is the system locale's language, when known (see
/// [`FontCollection::from_fonts_xml`]). Fallback files are read on the UI thread when text
/// first needs them; [`load_in_background`] reads them on a worker instead.
///
/// # Errors
/// Only when `fonts.xml` is unusable and `single()` fails too.
#[cfg(test)]
pub fn load(
    xml_path: &Path,
    dir: &Path,
    prefer_lang: Option<&str>,
    single: impl FnOnce() -> Result<Font, TextError>,
) -> Result<(FontCollection, FontSource), TextError> {
    load_with(xml_path, dir, prefer_lang, single, None)
}

/// [`load`], with fallback font files read on a worker thread (see
/// [`FontCollection::read_in_background`]), so the first Japanese character or emoji never
/// waits on a 32 MB file. `notify` runs on that thread after each answer. The host must then,
/// on the UI thread, call [`framebind_text::TextPainter::poll_fonts`] and lay every text out again
/// when it is true; until then such text shows the primary font's `.notdef`. A worker that
/// cannot be started leaves only the primary font ([`FontSource::NoWorker`]).
///
/// # Errors
/// As [`load`].
pub fn load_in_background(
    xml_path: &Path,
    dir: &Path,
    prefer_lang: Option<&str>,
    single: impl FnOnce() -> Result<Font, TextError>,
    notify: impl Fn() + Send + 'static,
) -> Result<(FontCollection, FontSource), TextError> {
    load_with(xml_path, dir, prefer_lang, single, Some(Box::new(notify)))
}

fn load_with(
    xml_path: &Path,
    dir: &Path,
    prefer_lang: Option<&str>,
    single: impl FnOnce() -> Result<Font, TextError>,
    notify: Option<Box<dyn Fn() + Send>>,
) -> Result<(FontCollection, FontSource), TextError> {
    let problem = match read_capped(xml_path, MAX_XML_BYTES).and_then(|b| String::from_utf8(b).ok())
    {
        Some(xml) => {
            let dir = dir.to_path_buf();
            match FontCollection::from_fonts_xml(&xml, prefer_lang, move |name| {
                read_font(&dir, name)
            }) {
                Ok(mut fonts) => {
                    let source = match notify.map(|n| fonts.read_in_background(n)) {
                        Some(Err(_)) => FontSource::NoWorker,
                        _ => FontSource::System,
                    };
                    return Ok((fonts, source));
                }
                Err(_) => FontsXmlProblem::Refused,
            }
        }
        None => FontsXmlProblem::Unreadable,
    };
    Ok((
        FontCollection::single(single()?),
        FontSource::Single(problem),
    ))
}

/// Reads `dir/name` when `name` is a plain font file name.
fn read_font(dir: &Path, name: &str) -> Option<FontData> {
    if !is_plain_file_name(name) {
        return None;
    }
    let path: PathBuf = dir.join(name);
    read_font_file(&path, MAX_FONT_BYTES)
}

/// The font file Kotlin named, used alone when `fonts.xml` cannot be: mapped when it is on a
/// system partition, else read whole as [`Font::load_file`] reads it.
///
/// # Errors
/// As [`Font::load_file`].
pub fn load_font_file(path: &Path) -> Result<Font, TextError> {
    match map_font(path, MAX_FONT_BYTES) {
        Some(bytes) => Font::from_data(bytes, 0),
        None => Font::load_file(path),
    }
}

/// The bytes of a font file of at most `max` bytes: mapped when it is on a read-only system
/// partition, else read (and also when mapping fails, so a font never goes missing for it).
fn read_font_file(path: &Path, max: u64) -> Option<FontData> {
    map_font(path, max).or_else(|| read_capped(path, max).map(FontData::from))
}

/// A single path component made of letters, digits, `-`, `_`, `+` and `.`, not starting with
/// a dot: no separators, no `..`, no absolute paths, no hidden files.
fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FONT_FILE_NAME_BYTES
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'.'))
}

/// The whole file, or `None` when it cannot be read, is not a regular file (a directory, a
/// device, a pipe) or is larger than `max` bytes. Symbolic links are followed.
fn read_capped(path: &Path, max: u64) -> Option<Vec<u8>> {
    // Checked before opening too: opening a pipe for reading would block.
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    let mut bytes = Vec::new();
    // The take() also bounds a file that grows after the size check.
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

#[cfg(test)]
mod tests;
