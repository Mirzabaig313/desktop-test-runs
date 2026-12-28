//! The fallback chain of an Android `fonts.xml`, for [`FontCollection::from_chain`].

use framebind_text::{ChainFont, FaceName, FontCollection, FontData, TextError};

use super::fonts_xml::{self, Family, FontEntry};

/// The font collection of `xml`. Only the primary font is read now; `load` reads the others by file
/// name when text first needs them.
///
/// # Errors
/// [`TextError::BadFontList`] when the file is malformed or its default font cannot be read,
/// [`TextError::BadFont`] when that font does not parse.
pub(crate) fn collection<D: Into<FontData>>(
    xml: &str,
    prefer_lang: Option<&str>,
    load: impl FnMut(&str) -> Option<D> + Send + 'static,
) -> Result<FontCollection, TextError> {
    let (primary, fallbacks) = font_list(xml, prefer_lang)?;
    // No language: the list is already in order.
    FontCollection::from_chain(primary, fallbacks, None, load)
}

/// The primary font and the fallbacks of `xml`.
///
/// - The primary is the regular font of the family `sans-serif`, or of the first family.
/// - The fallbacks are the regular fonts of the unnamed families, in file order. The `elegant`
///   variants are left out, as the compact ones suit UI line heights.
/// - Families in the language of `prefer_lang` come first. For Chinese the script counts too:
///   Traditional for a Hant script or a TW, HK or MO region, else Simplified.
/// - Of equal fallbacks the first stays.
///
/// `from_chain` could order the list too, but it merges equal faces and their language tags before
/// it looks at the language, which gives another order.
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

/// Keeps the first entry of each file and face.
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

fn regular_of(family: &Family) -> Option<ChainFont> {
    let font = regular(&family.fonts)?;
    Some(ChainFont::new(
        font.file.clone(),
        FaceName::Index(font.index),
        family.langs.clone(),
    ))
}

/// Upright and closest to weight 400, else the first font. `fallbackFor` fonts stand in for the
/// serif family only and are never picked.
fn regular(fonts: &[FontEntry]) -> Option<&FontEntry> {
    let usable = || fonts.iter().filter(|f| !f.fallback_for);
    usable()
        .filter(|f| !f.italic)
        .min_by_key(|f| (i32::from(f.weight) - 400).abs())
        .or_else(|| usable().next())
}

/// "ja" of "ja-JP" or "ja_JP". `None` for "und" and "".
fn language(tag: &str) -> Option<&str> {
    let lang = tag.split(['-', '_']).next()?.trim();
    (!lang.is_empty() && !lang.eq_ignore_ascii_case("und")).then_some(lang)
}

/// The four-letter script subtag, such as "Hant".
fn script(tag: &str) -> Option<&str> {
    tag.split(['-', '_'])
        .skip(1)
        .find(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_alphabetic()))
}

/// What the system locale asks of the fallback order. `framebind-text` keeps the same rule private;
/// the test `the_order_is_from_chains` compares the two.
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

    /// 0 for the language (and, for Chinese, the script), 1 for the language in another script, 2
    /// for anything else.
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
