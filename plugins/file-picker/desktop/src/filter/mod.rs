//! What the dialog offers for the types asked for. Windows filters by the ends of names, so each
//! type is looked up in the registry's file types: the `Content Type` of each extension's key, and
//! the one extension that the MIME database names for a type.
//!
//! The registry is hostile input: every program the user runs can write its own file types.

use std::collections::BTreeSet;

use zeroize::Zeroizing;

/// The type that offers every file.
const ANY_TYPE: &str = "*/*";

/// The longest name of a registry key, in UTF-16 units (Microsoft's "Registry Element Size
/// Limits"), and so the longest extension with its dot.
pub(crate) const MAX_KEY_UNITS: usize = 255;

/// The most keys looked through for extensions. With more, the dialog offers every file.
pub(crate) const MAX_CLASS_KEYS: u32 = 65_536;

/// The most extensions one filter names. With more, the dialog offers every file.
pub(crate) const MAX_FILTER_EXTENSIONS: usize = 1_024;

/// The characters no file name has, and `;`, which parts the patterns of a filter.
const NOT_IN_PATTERN: &str = "<>:\"/\\|?*;";

/// One key under the system's file types, by its place among them.
pub(crate) enum ClassKey {
    /// Its name.
    Named(Vec<u16>),
    /// There is no key at this place, nor at a later one.
    End,
    /// The keys cannot be read.
    Unreadable,
}

/// The system's file types, as the registry has them.
pub(crate) trait Classes {
    /// The key at `index`, in the system's own order.
    fn key_at(&self, index: u32) -> ClassKey;

    /// The MIME type registered for `extension`, which starts with its dot; `None` for none, and
    /// for one that is not ASCII text or is longer than a type can be.
    fn type_of(&self, extension: &[u16]) -> Option<Zeroizing<String>>;

    /// The extension that the MIME database names for `mime_type`.
    fn extension_of(&self, mime_type: &str) -> Option<Vec<u16>>;
}

/// The dialog's one filter: both texts end in a NUL.
pub(crate) struct Filter {
    /// What the user reads: the types themselves.
    pub(crate) name: Vec<u16>,
    /// `*.jpg;*.png`.
    pub(crate) patterns: Vec<u16>,
}

impl Filter {
    /// The filter for `types`; `None` when the dialog offers every file: for no type, for
    /// `*/*`, and when the system has no extension for one of the types, since a file the user
    /// cannot choose is worse than a longer list.
    pub(crate) fn of(types: &[&str], classes: &impl Classes) -> Option<Filter> {
        if types.is_empty() || types.contains(&ANY_TYPE) {
            return None;
        }
        let mut found = Found::new(types);
        for mime_type in types {
            // An exact type only: the database has no key with a `*`.
            let extension = classes.extension_of(mime_type);
            if let Some(extension) = extension.as_deref().and_then(read_extension) {
                found.take(&extension, mime_type);
            }
        }
        found.look_through(classes)?;
        found.into_filter()
    }
}

/// The extensions found so far.
struct Found<'a> {
    /// Each type asked for, and whether an extension was found for it.
    types: Vec<(&'a str, bool)>,
    /// In lower case, so one is named once.
    extensions: BTreeSet<String>,
}

impl<'a> Found<'a> {
    fn new(types: &[&'a str]) -> Found<'a> {
        Found {
            types: types.iter().map(|each| (*each, false)).collect(),
            extensions: BTreeSet::new(),
        }
    }

    /// Takes `extension` when its type, `mime_type`, is one of those asked for.
    fn take(&mut self, extension: &str, mime_type: &str) {
        for (asked, is_found) in &mut self.types {
            if covers(asked, mime_type) {
                *is_found = true;
                self.extensions.insert(extension.to_lowercase());
            }
        }
    }

    /// Takes every extension of `classes` with a type asked for; `None` when they cannot all be
    /// looked at.
    fn look_through(&mut self, classes: &impl Classes) -> Option<()> {
        for index in 0..MAX_CLASS_KEYS {
            let name = match classes.key_at(index) {
                ClassKey::Named(name) => name,
                ClassKey::End => return Some(()),
                ClassKey::Unreadable => return None,
            };
            let Some(extension) = read_extension(&name) else {
                continue;
            };
            if let Some(mime_type) = classes.type_of(&name) {
                self.take(&extension, &mime_type);
            }
        }
        None
    }

    fn into_filter(self) -> Option<Filter> {
        let is_whole = self.types.iter().all(|(_, is_found)| *is_found);
        if !is_whole || self.extensions.len() > MAX_FILTER_EXTENSIONS {
            return None;
        }
        let types: Vec<&str> = self.types.iter().map(|(each, _)| *each).collect();
        let patterns: Vec<String> = self
            .extensions
            .iter()
            .map(|each| format!("*{each}"))
            .collect();
        Some(Filter {
            name: with_nul(&types.join(", ")),
            patterns: with_nul(&patterns.join(";")),
        })
    }
}

/// Whether `asked`, a type with or without a wildcard as its subtype, covers `mime_type`.
fn covers(asked: &str, mime_type: &str) -> bool {
    let is_same_kind = |kind: &str| {
        mime_type
            .split_once('/')
            .is_some_and(|(found, _)| found.eq_ignore_ascii_case(kind))
    };
    match asked.strip_suffix("/*") {
        Some(kind) => is_same_kind(kind),
        None => mime_type.eq_ignore_ascii_case(asked),
    }
}

/// The extension that a key's name is: a dot and at least one character, none that would make its
/// pattern another one.
fn read_extension(name: &[u16]) -> Option<String> {
    if name.len() > MAX_KEY_UNITS || name.first() != Some(&u16::from(b'.')) {
        return None;
    }
    let extension = String::from_utf16(name).ok()?;
    let is_plain = |c: char| !c.is_control() && !NOT_IN_PATTERN.contains(c);
    (extension.len() > 1 && extension.chars().all(is_plain)).then_some(extension)
}

/// The text of a `Content Type`: ASCII, as every type is, and `None` for any other. It says
/// something of the picked file, so it wipes itself, and its one block never grows.
pub(crate) fn read_type(units: &[u16]) -> Option<Zeroizing<String>> {
    let mut mime_type = Zeroizing::new(String::with_capacity(units.len()));
    for unit in units {
        let byte = u8::try_from(*unit).ok().filter(u8::is_ascii)?;
        mime_type.push(char::from(byte));
    }
    Some(mime_type)
}

/// `text` as UTF-16 with a final NUL. A type and an extension hold no NUL: the wire's grammar and
/// [`read_extension`] see to it.
pub(crate) fn with_nul(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests;
