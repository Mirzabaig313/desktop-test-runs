//! The fallback chain an Android `fonts.xml` describes, as the list
//! [`FontCollection::from_chain`] takes.

use framebind_text::{ChainFont, FaceName, FontCollection, FontData, TextError};

use super::fonts_xml::{self, Family, FontEntry};

/// The font collection of an Android `fonts.xml` (the 12 to 15 format), in the order
/// [`font_list`] gives.
///
/// `load` reads a font file by the name `fonts.xml` gives. Only the primary font is read now;
/// fallbacks are read when text first needs them, on the calling thread unless
/// [`FontCollection::read_in_background`] moves that to a worker.
///
/// # Errors
/// [`TextError::BadFontList`] when the file is malformed or its default font cannot be read,
/// [`TextError::BadFont`] when that font does not parse. The caller then falls back to
/// [`FontCollection::single`].
pub(crate) fn collection<D: Into<FontData>>(
    xml: &str,
    prefer_lang: Option<&str>,
    load: impl FnMut(&str) -> Option<D> + Send + 'static,
) -> Result<FontCollection, TextError> {
    let (primary, fallbacks) = font_list(xml, prefer_lang)?;
    // No language: the list is in its order already, and holds each face once.
    FontCollection::from_chain(primary, fallbacks, None, load)
}

/// The primary font and the fallbacks of `xml`:
/// - the primary font is the regular (400, upright) font of the family named `sans-serif` (or
///   of the first family when none has that name);
/// - then each unnamed family in file order, by its regular font, skipping `variant="elegant"`
///   families (the compact ones suit UI line heights) and the serif-only `fallbackFor` fonts;
/// - with `prefer_lang` (a BCP 47 tag such as `"ja-JP"` or `"zh-Hant-HK"`, or just a language),
///   families whose `lang` has the same language move to the front of the fallbacks, keeping
///   their order. For Chinese, Traditional (`zh-Hant`) families come first for a Hant script or
///   a TW, HK or MO region, and Simplified (`zh-Hans`) ones otherwise. That puts the right CJK
///   face first on a Japanese, Korean or Chinese phone;
/// - of the fallbacks with the same file and face the first in that order stays, and takes no
///   language tag of the others.
///
/// The order is made here and not by `from_chain`, which merges equal faces, tags included,
/// before it looks at the language: a face listed twice would get another place and other tags.
fn font_list(
    xml: &str,
    prefer_lang: Option<&str>,
) -> Result<(ChainFont, Vec<ChainFont>), TextError> {
    let families = fonts_xml::parse(xml).map_err(|_| TextError::BadFontList)?;
    let default = families
        .iter()
        .find(|f| f.name.as_deref() == Some("sans-serif"))
        .or_else(|| families.first())
        .ok_or(TextError::BadFontList)?;
    let primary = regular_of(default).ok_or(TextError::BadFontList)?;
    let mut fallbacks: Vec<ChainFont> = families
        .iter()
        .filter(|f| f.name.is_none() && f.variant.as_deref() != Some("elegant"))
        .filter_map(regular_of)
        .collect();
    if let Some(pref) = prefer_lang.and_then(LocalePref::parse) {
        fallbacks.sort_by_cached_key(|font| pref.rank(&font.langs));
    }
    Ok((primary, without_duplicates(fallbacks)))
}

/// `fonts` with each file and face once, in the place of its first entry.
fn without_duplicates(fonts: Vec<ChainFont>) -> Vec<ChainFont> {
    let mut kept: Vec<ChainFont> = Vec::with_capacity(fonts.len());
    for font in fonts {
        if !kept
            .iter()
            .any(|k| k.file == font.file && k.face == font.face)
        {
            kept.push(font);
        }
    }
    kept
}

/// The regular font of `family` as a chain entry with the family's language tags.
fn regular_of(family: &Family) -> Option<ChainFont> {
    let font = regular(&family.fonts)?;
    Some(ChainFont::new(
        font.file.clone(),
        FaceName::Index(font.index),
        family.langs.clone(),
    ))
}

/// The regular face of a family: upright and closest to weight 400 (the first such), else the
/// first font. Serif-only `fallbackFor` fonts are never picked.
fn regular(fonts: &[FontEntry]) -> Option<&FontEntry> {
    let usable = || fonts.iter().filter(|f| !f.fallback_for);
    usable()
        .filter(|f| !f.italic)
        .min_by_key(|f| (i32::from(f.weight) - 400).abs())
        .or_else(|| usable().next())
}

/// The language subtag of a locale tag ("ja" from "ja-JP" or "ja_JP"); none for "und" or "".
fn language(tag: &str) -> Option<&str> {
    let lang = tag.split(['-', '_']).next()?.trim();
    (!lang.is_empty() && !lang.eq_ignore_ascii_case("und")).then_some(lang)
}

/// The script subtag of a locale tag (four letters, such as "Hant").
fn script(tag: &str) -> Option<&str> {
    tag.split(['-', '_'])
        .skip(1)
        .find(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// What the system locale asks of the fallback order: the rule `FontCollection::from_chain`
/// orders its list by, which `framebind-text` keeps private. The test
/// `the_order_is_from_chains` holds the two together.
struct LocalePref<'a> {
    lang: &'a str,
    /// For Chinese only: "Hant" or "Hans".
    script: Option<&'static str>,
}

impl<'a> LocalePref<'a> {
    fn parse(tag: &'a str) -> Option<LocalePref<'a>> {
        let lang = language(tag)?;
        let script = lang.eq_ignore_ascii_case("zh").then(|| {
            let traditional = match script(tag) {
                Some(s) => s.eq_ignore_ascii_case("Hant"),
                None => tag
                    .split(['-', '_'])
                    .skip(1)
                    .any(|p| ["TW", "HK", "MO"].iter().any(|r| p.eq_ignore_ascii_case(r))),
            };
            if traditional { "Hant" } else { "Hans" }
        });
        Some(LocalePref { lang, script })
    }

    /// 0: the language (and, for Chinese, the script); 1: the language in another script;
    /// 2: anything else.
    fn rank(&self, langs: &[String]) -> u8 {
        let mut best = 2;
        for tag in langs {
            if !language(tag).is_some_and(|l| l.eq_ignore_ascii_case(self.lang)) {
                continue;
            }
            match self.script {
                Some(want) if !script(tag).is_some_and(|s| s.eq_ignore_ascii_case(want)) => {
                    best = 1;
                }
                _ => return 0,
            }
        }
        best
    }
}

#[cfg(test)]
mod tests;
