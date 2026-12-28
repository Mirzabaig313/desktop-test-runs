//! The device's language and region as a BCP 47 tag.

use std::fmt;

/// The longest tag [`Locale::parse`] accepts, in bytes.
pub const MAX_LOCALE_TAG_BYTES: usize = 64;

/// The limit of BCP 47.
const MAX_SUBTAG_BYTES: usize = 8;

/// A BCP 47 language tag such as "en", "en-GB" or "zh-Hant-TW". [`Locale::parse`] checks its form
/// and not whether the language or the region exists.
///
/// A `Locale` is `Copy` and holds the tag in a fixed buffer, letter case as given.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Locale {
    /// Zeros after `len`, so that the derived equality compares tags.
    bytes: [u8; MAX_LOCALE_TAG_BYTES],
    len: u8,
}

impl Locale {
    /// The undetermined language, "und", which [`Env::locale`](crate::Env::locale) holds when the
    /// host gave none.
    pub const UNDETERMINED: Locale = {
        let mut bytes = [0; MAX_LOCALE_TAG_BYTES];
        bytes[0] = b'u';
        bytes[1] = b'n';
        bytes[2] = b'd';
        Locale { bytes, len: 3 }
    };

    /// Parses `tag`. `None` unless it is 1 to [`MAX_LOCALE_TAG_BYTES`] bytes long and made of
    /// subtags of 1 to 8 ASCII letters and digits, separated by single hyphens.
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
        // The buffer holds only ASCII, so the fallback is never taken.
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("und")
    }

    /// The language: "en" of "en-GB".
    pub fn language(&self) -> &str {
        self.tag().split('-').next().unwrap_or_default()
    }

    /// The script, if the tag has one: "Hant" of "zh-Hant-TW".
    pub fn script(&self) -> Option<&str> {
        self.script_and_region().0
    }

    /// The region, if the tag has one: "GB" of "en-GB", "419" of "es-419".
    pub fn region(&self) -> Option<&str> {
        self.script_and_region().1
    }

    /// Reads the subtags in BCP 47's order: language, up to three extended language subtags,
    /// script, region.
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
