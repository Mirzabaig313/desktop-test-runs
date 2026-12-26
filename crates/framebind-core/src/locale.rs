//! The device's language and region as a checked BCP 47 tag ([`Locale`]), for
//! [`Env::locale`](crate::Env::locale).

use std::fmt;

/// The longest tag [`Locale::parse`] keeps, in bytes; a longer tag is refused. A tag is ASCII,
/// so a byte is a character.
pub const MAX_LOCALE_TAG_BYTES: usize = 64;

/// The longest subtag [`Locale::parse`] keeps, in bytes (BCP 47's limit of 8 characters); a tag
/// with a longer subtag is refused.
const MAX_SUBTAG_BYTES: usize = 8;

/// A language tag in BCP 47's form ("en", "en-GB", "zh-Hant-TW"), checked when made: 1 to
/// [`MAX_LOCALE_TAG_BYTES`] bytes of ASCII letters, digits and hyphens, split by single
/// hyphens into subtags of 1 to 8 characters. The tag is kept as given, letter case
/// included; [`Locale::parse`] checks its form, not whether its language or region exists.
///
/// The tag lives in a fixed buffer inside the value, so a `Locale` is `Copy` and writing one to
/// a signal allocates nothing. `Debug` prints the tag: a language setting is not user text.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Locale {
    /// The tag's bytes, then zeros: every byte past `len` is 0, so the derived equality
    /// compares tags.
    bytes: [u8; MAX_LOCALE_TAG_BYTES],
    len: u8,
}

impl Locale {
    /// The undetermined language, "und": what [`Env::locale`](crate::Env::locale) holds when
    /// the host gave no locale.
    pub const UNDETERMINED: Locale = {
        let mut bytes = [0; MAX_LOCALE_TAG_BYTES];
        bytes[0] = b'u';
        bytes[1] = b'n';
        bytes[2] = b'd';
        Locale { bytes, len: 3 }
    };

    /// `tag` as a locale, or `None` when it is not 1 to [`MAX_LOCALE_TAG_BYTES`] bytes of ASCII
    /// letters, digits and hyphens whose subtags each hold 1 to 8 characters (so no leading,
    /// trailing or doubled hyphen).
    ///
    /// ```
    /// use framebind_core::Locale;
    ///
    /// let brazil = Locale::parse("pt-BR");
    /// assert_eq!(brazil.as_ref().map(Locale::language), Some("pt"));
    /// assert_eq!(brazil.as_ref().and_then(Locale::region), Some("BR"));
    /// assert_eq!(Locale::parse("not a tag"), None);
    /// ```
    pub fn parse(tag: &str) -> Option<Locale> {
        let well_formed = !tag.is_empty()
            && tag.len() <= MAX_LOCALE_TAG_BYTES
            && tag.split('-').all(|sub| {
                (1..=MAX_SUBTAG_BYTES).contains(&sub.len())
                    && sub.bytes().all(|b| b.is_ascii_alphanumeric())
            });
        if !well_formed {
            return None;
        }
        let mut bytes = [0; MAX_LOCALE_TAG_BYTES];
        bytes[..tag.len()].copy_from_slice(tag.as_bytes());
        Some(Locale {
            bytes,
            len: u8::try_from(tag.len()).ok()?,
        })
    }

    /// The whole tag, as given to [`Locale::parse`].
    pub fn tag(&self) -> &str {
        // Only `parse` and `UNDETERMINED` fill the buffer, both with ASCII, so the fallback is
        // never taken.
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("und")
    }

    /// The first subtag: the language ("en" of "en-GB").
    pub fn language(&self) -> &str {
        self.tag().split('-').next().unwrap_or_default()
    }

    /// The script subtag ("Hant" of "zh-Hant-TW"): a subtag of 4 letters after the language
    /// and any extended language subtags (3 letters each), or `None`.
    pub fn script(&self) -> Option<&str> {
        self.script_and_region().0
    }

    /// The region subtag ("GB" of "en-GB", "419" of "es-419"): a subtag of 2 letters or 3
    /// digits after the language, any extended language subtags and the script, or `None`.
    pub fn region(&self) -> Option<&str> {
        self.script_and_region().1
    }

    /// The script and region subtags, read in BCP 47's order: the language, up to three
    /// extended language subtags, then the script, then the region.
    fn script_and_region(&self) -> (Option<&str>, Option<&str>) {
        let all = |sub: &str, len: usize, kind: fn(&u8) -> bool| {
            sub.len() == len && sub.bytes().all(|b| kind(&b))
        };
        let extended = |sub: &&str| all(sub, 3, u8::is_ascii_alphabetic);
        let script = |sub: &&str| all(sub, 4, u8::is_ascii_alphabetic);
        let region =
            |sub: &&str| all(sub, 2, u8::is_ascii_alphabetic) || all(sub, 3, u8::is_ascii_digit);
        let mut rest = self.tag().split('-').skip(1).peekable();
        let mut extended_seen = 0;
        while extended_seen < 3 && rest.next_if(extended).is_some() {
            extended_seen += 1;
        }
        (rest.next_if(script), rest.next_if(region))
    }
}

impl fmt::Debug for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Locale").field(&self.tag()).finish()
    }
}
