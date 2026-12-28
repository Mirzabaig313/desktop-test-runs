//! The font chain: [`FontCollection::from_chain`] and the entries it takes.

use std::fmt;

use super::{Coverage, FontCollection, FontLoader, LocalePref, Slot, Source, State};
use crate::font::{Font, FontData, TextError, find_postscript};

/// Which face of a font file a chain entry means.
///
/// `Debug` prints the variant and a face index, never a name.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FaceName {
    /// The face at this index of the file. 0 for a single-face file.
    Index(u32),
    /// The face with this PostScript name: the first face of the file with that name, else the
    /// first with a variation named instance of that name. At most
    /// [`MAX_COLLECTION_FACES`](crate::MAX_COLLECTION_FACES) faces are searched. A name no face has
    /// makes the entry unreadable.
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

/// An entry of a font chain (see [`FontCollection::from_chain`]).
///
/// `Debug` prints the length of the file name, the face and the number of tags.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChainFont {
    /// The file, as the loader given to [`FontCollection::from_chain`] takes it.
    pub file: String,
    /// The face of the file.
    pub face: FaceName,
    /// BCP 47 language tags the entry covers, such as `ja`, `zh-Hant-HK`, `th-Thai` or `und-Zsye`
    /// (emoji). They decide which entries are tried first for a script, and the order for the
    /// user's language. An entry with none is reached only by the plain scan of the chain.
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

/// Keeps each file and face once, in the place of its first entry, which takes the language tags of
/// the later ones.
fn merge_duplicates(fonts: Vec<ChainFont>) -> Vec<ChainFont> {
    let mut kept: Vec<ChainFont> = Vec::with_capacity(fonts.len());
    for font in fonts {
        let Some(first) = kept
            .iter_mut()
            .find(|k| k.file == font.file && k.face == font.face)
        else {
            kept.push(font);
            continue;
        };
        for tag in font.langs {
            if !first.langs.contains(&tag) {
                first.langs.push(tag);
            }
        }
    }
    kept
}

/// Orders `fonts` by [`LocalePref::rank`]. Entries of the same rank keep their order.
fn sort_by_locale(fonts: &mut [ChainFont], pref: &LocalePref<'_>) {
    fonts.sort_by_cached_key(|font| pref.rank(&font.langs));
}

impl FontCollection {
    /// Builds a fallback chain from the list a platform gives.
    ///
    /// - The primary font is read through `load` at once and is font id 0. A fallback for the same
    ///   file and face is dropped.
    /// - Entries with the same file and an equal [`FaceName`] are merged into the first. One face
    ///   given by name and by index stays two entries.
    /// - `prefer_lang` is a BCP 47 tag such as `"ja-JP"`. Entries of that language come first. For
    ///   Chinese, Traditional entries come first for a Hant script or a TW, HK or MO region,
    ///   Simplified ones otherwise.
    /// - Fallbacks are read when text first needs them, on the calling thread unless
    ///   [`FontCollection::read_in_background`] moves that to a worker.
    ///
    /// `load` reads the file named by [`ChainFont::file`]. An entry for which it returns `None` is
    /// never used.
    ///
    /// # Errors
    /// [`TextError::BadFontList`] when the primary file cannot be read or has no face of the given
    /// name, [`TextError::BadFont`] when that font does not parse. The caller can then fall back to
    /// [`FontCollection::single`].
    pub fn from_chain<D: Into<FontData>>(
        primary: ChainFont,
        fallbacks: Vec<ChainFont>,
        prefer_lang: Option<&str>,
        mut load: impl FnMut(&str) -> Option<D> + Send + 'static,
    ) -> Result<Self, TextError> {
        let mut fallbacks = merge_duplicates(fallbacks);
        if let Some(pref) = prefer_lang.and_then(LocalePref::parse) {
            sort_by_locale(&mut fallbacks, &pref);
        }
        Self::assemble(
            primary,
            fallbacks,
            Box::new(move |file| load(file).map(Into::into)),
        )
    }

    /// Reads `primary` and gives each fallback an unread slot, except those that mean the primary's
    /// face.
    fn assemble(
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
        Ok(FontCollection::of_slots(font, slots, Source::Inline(load)))
    }
}

#[cfg(test)]
mod tests;
