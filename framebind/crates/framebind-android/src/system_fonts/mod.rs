//! The system fonts: `/system/etc/fonts.xml` and the files it names in `/system/fonts`.
//!
//! A name from `fonts.xml` can never reach another directory. Files on the read-only system
//! partitions are mapped (see [`framebind_host::mapped_file`]). Any other file is read into memory.

use std::path::{Path, PathBuf};

use framebind_core::Locale;
use framebind_text::{Font, FontCollection, FontData, TextError};

use framebind_host::mapped_file::{MAX_FONT_BYTES, map_font};

pub(crate) mod chain;
pub(crate) mod fonts_xml;

pub const FONTS_XML: &str = "/system/etc/fonts.xml";
pub const FONTS_DIR: &str = "/system/fonts";

/// Android 15's `fonts.xml` is about 90 KB.
const MAX_XML_BYTES: u64 = 1 << 20;
/// The usual file-system limit.
const MAX_FONT_FILE_NAME_BYTES: usize = 255;

/// Whether a locale tag may order the fallback fonts. The rule is [`Locale::parse`]'s, which
/// `Env::locale` follows too, without the undetermined `und`.
pub(crate) fn is_usable_locale_tag(tag: &str) -> bool {
    Locale::parse(tag).is_some_and(|locale| locale != Locale::UNDETERMINED)
}

#[derive(Debug, PartialEq, Eq)]
pub enum FontSource {
    System,
    /// The primary font of `fonts.xml` only, as the worker thread for its fallbacks could not
    /// start.
    NoWorker,
    /// Only the font Kotlin named, as `fonts.xml` could not be used.
    Single(FontsXmlProblem),
}

#[derive(Debug, PartialEq, Eq)]
pub enum FontsXmlProblem {
    /// Missing, unreadable, too large or not UTF-8.
    Unreadable,
    /// Malformed, or its default font would not load.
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

/// The font chain of `xml_path` with files from `dir`, else `single()` alone. Fallback files are
/// read on the calling thread when text first needs them.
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

/// The font chain of `xml_path` with files from `dir`, else `single()` alone. `prefer_lang` is the
/// system locale's tag.
///
/// Fallback files are read on a worker thread, and `notify` runs there after each answer. The host
/// then has to call [`framebind_text::TextPainter::poll_fonts`] on the UI thread and lay every text
/// out again when it returns true.
///
/// # Errors
/// Only when `fonts.xml` is unusable and `single()` fails too.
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
            match chain::collection(&xml, prefer_lang, move |name| read_font(&dir, name)) {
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

fn read_font(dir: &Path, name: &str) -> Option<FontData> {
    if !is_plain_file_name(name) {
        return None;
    }
    let path: PathBuf = dir.join(name);
    read_font_file(&path, MAX_FONT_BYTES)
}

/// The font file Kotlin named, for when `fonts.xml` cannot be used.
///
/// # Errors
/// As [`Font::load_file`].
pub fn load_font_file(path: &Path) -> Result<Font, TextError> {
    match map_font(path, MAX_FONT_BYTES) {
        Some(bytes) => Font::from_data(bytes, 0),
        None => Font::load_file(path),
    }
}

/// Mapped where possible, else read, so a font never goes missing because it cannot be mapped.
fn read_font_file(path: &Path, max: u64) -> Option<FontData> {
    map_font(path, max).or_else(|| read_capped(path, max).map(FontData::from))
}

/// No separators, no `..`, no absolute paths and no hidden files.
fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FONT_FILE_NAME_BYTES
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'.'))
}

/// `None` when the file cannot be read, is not a regular file or is larger than `max` bytes.
fn read_capped(path: &Path, max: u64) -> Option<Vec<u8>> {
    framebind_host::mapped_file::read_font(path, max)
}

#[cfg(test)]
mod tests;
