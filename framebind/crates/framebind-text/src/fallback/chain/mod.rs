//! The generic font chain: [`FontCollection::from_chain`], the entries it takes, and the steps
//! `from_fonts_xml` shares with it (the locale order and the duplicate rule).

use std::fmt;

use super::{Coverage, FontCollection, FontLoader, LocalePref, Slot, Source, State};
use crate::font::{Font, FontData, TextError, find_postscript};

/// Which face of a font file a chain entry means.
///
/// `Debug` prints the variant and a face index, never a name.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FaceName {
    /// The face at this index of the file (0 for a single-face file).
    Index(u32),
    /// The face whose PostScript name is this. It is looked for each time the file is read: the
    /// first face of a collection (of at most [`MAX_COLLECTION_FACES`](crate::MAX_COLLECTION_FACES)
    /// faces scanned) whose `name` table gives it as name id 6, else the first with a variation
    /// named instance of that PostScript name. A name no face carries makes the entry
    /// unreadable. An entry for a face by name and one for the same face by index are two
    /// entries: they are told apart before any file is read.
    PostScript(String),
}

impl fmt::Debug for FaceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FaceName::Index(index) => f.debug_tuple("Index").field(index).finish(),
            FaceName::PostScript(_) => f
                .debug_tuple("PostScript")
                .field(&format_args!(".."))
                .finish(),
        }
    }
}

/// One entry of a font chain (see [`FontCollection::from_chain`]): a face of a font file and
/// the language tags that steer the lookup of fallback fonts.
///
/// `Debug` prints the length of the file name, the face and the number of tags.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChainFont {
    /// The file, as the loader given to [`FontCollection::from_chain`] takes it.
    pub file: String,
    /// The face of the file.
    pub face: FaceName,
    /// BCP 47 language tags the entry covers, such as `ja`, `zh-Hant-HK`, `th-Thai` or
    /// `und-Zsye` (emoji). They decide which entry a script's first character looks in, and
    /// how the entries are ordered for the user's language. An entry with none is reached by
    /// the plain scan of the chain only.
    pub langs: Vec<String>,
}

impl fmt::Debug for ChainFont {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChainFont")
            .field("file_len", &self.file.len())
            .field("face", &self.face)
            .field("langs", &self.langs.len())
            .finish()
    }
}

impl ChainFont {
    /// An entry for `face` of `file` with these language tags.
    pub const fn new(file: String, face: FaceName, langs: Vec<String>) -> ChainFont {
        ChainFont { file, face, langs }
    }
}

/// What to do with a later entry for a file and face already in the list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Duplicates {
    /// Drop it.
    Drop,
    /// Drop it, and add its language tags to the first one.
    MergeTags,
}

/// `fonts` with each file and face once, in the place of its first entry.
pub(super) fn dedupe(fonts: Vec<ChainFont>, how: Duplicates) -> Vec<ChainFont> {
    let mut kept: Vec<ChainFont> = Vec::with_capacity(fonts.len());
    for font in fonts {
        let Some(first) = kept
            .iter_mut()
            .find(|k| k.file == font.file && k.face == font.face)
        else {
            kept.push(font);
            continue;
        };
        if how == Duplicates::MergeTags {
            for tag in font.langs {
                if !first.langs.contains(&tag) {
                    first.langs.push(tag);
                }
            }
        }
    }
    kept
}

/// Orders `fonts` by how well their language tags match `pref`: the language (and, for
/// Chinese, the script) first, then the language in another script, then the rest, each group
/// in its old order.
pub(super) fn sort_by_locale(fonts: &mut [ChainFont], pref: &LocalePref<'_>) {
    fonts.sort_by_cached_key(|font| pref.rank(&font.langs));
}

impl FontCollection {
    /// A fallback chain from a list a platform gives: `primary`, then `fallbacks`.
    ///
    /// - The primary font is read through `load` at once and is font id 0. A `fallbacks` entry
    ///   for the same file and face is dropped.
    /// - Entries with the same file and an equal [`FaceName`] are merged: the first stays in
    ///   its place and takes the language tags of the later ones. The names are compared as
    ///   given, so one face under a name and under an index stays two entries.
    /// - With `prefer_lang` (a BCP 47 tag such as `"ja-JP"` or `"zh-Hant-HK"`, or just a
    ///   language), entries tagged with that language come first, keeping their order. For
    ///   Chinese, Traditional (`zh-Hant`) entries come first for a Hant script or a TW, HK or
    ///   MO region, and Simplified (`zh-Hans`) ones otherwise; then come the entries of the
    ///   same language in another script, then the rest. Only this one tag steers the order.
    /// - Fallbacks are read when text first needs them, as [`FontCollection::from_fonts_xml`]
    ///   reads its own: on the calling thread unless [`FontCollection::read_in_background`]
    ///   moves that to a worker.
    ///
    /// `load` reads a font file by the name of [`ChainFont::file`], as owned bytes (`Vec<u8>`)
    /// or as [`FontData`] held by something else (a platform's mapping of the file). It returns
    /// `None` for a file it refuses; that entry is then never used.
    ///
    /// # Errors
    /// [`TextError::BadFontList`] when the primary file cannot be read or its
    /// [`FaceName::PostScript`] names no face, [`TextError::BadFont`] when that font does not
    /// parse. The caller then falls back to [`FontCollection::single`].
    pub fn from_chain<D: Into<FontData>>(
        primary: ChainFont,
        fallbacks: Vec<ChainFont>,
        prefer_lang: Option<&str>,
        mut load: impl FnMut(&str) -> Option<D> + Send + 'static,
    ) -> Result<Self, TextError> {
        let mut fallbacks = dedupe(fallbacks, Duplicates::MergeTags);
        if let Some(pref) = prefer_lang.and_then(LocalePref::parse) {
            sort_by_locale(&mut fallbacks, &pref);
        }
        Self::assemble(
            primary,
            fallbacks,
            Box::new(move |file| load(file).map(Into::into)),
        )
    }

    /// The collection of `primary`, read now, and `fallbacks`, already in order and without
    /// duplicates among themselves, one unread slot each. Drops the fallbacks that mean the
    /// primary's face.
    pub(super) fn assemble(
        primary: ChainFont,
        fallbacks: Vec<ChainFont>,
        mut load: FontLoader,
    ) -> Result<Self, TextError> {
        let bytes = load(&primary.file).ok_or(TextError::BadFontList)?;
        let index = match &primary.face {
            FaceName::Index(index) => *index,
            FaceName::PostScript(name) => {
                find_postscript(&bytes, name).ok_or(TextError::BadFontList)?
            }
        };
        let font = Font::from_data(bytes, index)?;
        let face = FaceName::Index(index);
        let mut slots = vec![Slot::new(
            &primary.file,
            &face,
            &primary.langs,
            State::Primary(Coverage::of(&font)),
            !font.color_format().has_color(),
        )];
        for entry in fallbacks {
            if entry.file == primary.file && (entry.face == primary.face || entry.face == face) {
                continue;
            }
            slots.push(Slot::new(
                &entry.file,
                &entry.face,
                &entry.langs,
                State::Unread,
                false,
            ));
        }
        Ok(FontCollection {
            primary: font,
            slots,
            source: Source::Inline(load),
            #[cfg(test)]
            paragraphs_shaped: 0,
            #[cfg(test)]
            slot_checks: 0,
            sensitive: false,
            retired_unseen: false,
            #[cfg(test)]
            asked: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests;
