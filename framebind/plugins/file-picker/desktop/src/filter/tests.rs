use std::cell::Cell;

use super::*;

/// A registry of `(key, its Content Type)`, with a MIME database of `(type, its Extension)`.
#[derive(Default)]
struct Registry {
    keys: Vec<(Vec<u16>, Option<String>)>,
    database: Vec<(&'static str, Vec<u16>)>,
    /// The place of a key that cannot be read.
    unreadable_at: Option<u32>,
    reads: Cell<u32>,
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

impl Registry {
    fn with(keys: &[(&str, &str)]) -> Registry {
        let keys = keys.iter().map(|(name, mime_type)| {
            let mime_type = (!mime_type.is_empty()).then(|| (*mime_type).to_owned());
            (units(name), mime_type)
        });
        Registry {
            keys: keys.collect(),
            ..Registry::default()
        }
    }
}

impl Classes for Registry {
    fn key_at(&self, index: u32) -> ClassKey {
        self.reads.set(self.reads.get() + 1);
        if self.unreadable_at == Some(index) {
            return ClassKey::Unreadable;
        }
        match self.keys.get(index as usize) {
            Some((name, _)) => ClassKey::Named(name.clone()),
            None => ClassKey::End,
        }
    }

    fn type_of(&self, extension: &[u16]) -> Option<Zeroizing<String>> {
        let key = self.keys.iter().find(|(name, _)| name == extension);
        assert_eq!(
            extension.first(),
            Some(&u16::from(b'.')),
            "only extensions are read"
        );
        key.and_then(|(_, mime_type)| mime_type.clone())
            .map(Zeroizing::new)
    }

    fn extension_of(&self, mime_type: &str) -> Option<Vec<u16>> {
        let entry = self.database.iter().find(|(name, _)| *name == mime_type);
        entry.map(|(_, extension)| extension.clone())
    }
}

/// The name and the patterns, each checked to end in its one NUL.
fn texts(filter: &Filter) -> (String, String) {
    let text = |units: &[u16]| {
        let (nul, rest) = units.split_last().expect("a NUL");
        assert_eq!(*nul, 0);
        assert!(!rest.contains(&0));
        String::from_utf16(rest).expect("text")
    };
    (text(&filter.name), text(&filter.patterns))
}

fn patterns(types: &[&str], registry: &Registry) -> Option<String> {
    Filter::of(types, registry).map(|filter| texts(&filter).1)
}

fn usual() -> Registry {
    Registry::with(&[
        ("*", "image/none"),
        (".jpg", "image/jpeg"),
        (".JPEG", "Image/JPEG"),
        (".pdf", "application/pdf"),
        (".png", "image/png"),
        (".zip", ""),
        ("jpegfile", "image/jpeg"),
        (".tar.gz", "application/gzip"),
    ])
}

#[test]
fn a_type_is_every_extension_the_system_has_for_it() {
    assert_eq!(
        patterns(&["image/jpeg"], &usual()).as_deref(),
        Some("*.jpeg;*.jpg")
    );
    assert_eq!(
        patterns(&["application/gzip"], &usual()).as_deref(),
        Some("*.tar.gz")
    );
}

#[test]
fn a_wildcard_is_every_extension_of_its_kind() {
    assert_eq!(
        patterns(&["image/*"], &usual()).as_deref(),
        Some("*.jpeg;*.jpg;*.png")
    );
}

#[test]
fn several_types_are_one_filter_named_by_them() {
    let filter = Filter::of(&["application/pdf", "image/*", "image/png"], &usual());
    let (name, patterns) = texts(&filter.expect("a filter"));
    assert_eq!(name, "application/pdf, image/*, image/png");
    assert_eq!(patterns, "*.jpeg;*.jpg;*.pdf;*.png");
}

#[test]
fn any_file_asks_for_no_filter_and_reads_nothing() {
    for types in [&[][..], &["*/*"], &["image/png", "*/*"]] {
        let registry = usual();
        assert!(Filter::of(types, &registry).is_none(), "{types:?}");
        assert_eq!(registry.reads.get(), 0, "{types:?}");
    }
}

#[test]
fn one_type_with_no_extension_offers_every_file() {
    for types in [
        &["application/x-unknown"][..],
        &["image/png", "application/x-unknown"],
        &["video/*", "image/*"],
        // Another type that starts the same way.
        &["image/pn"],
        &["imag/*"],
    ] {
        assert!(Filter::of(types, &usual()).is_none(), "{types:?}");
    }
}

#[test]
fn the_mime_database_adds_its_extension() {
    let mut registry = usual();
    registry.database = vec![("image/jpeg", units(".jpe")), ("text/x-a", units(".A"))];
    assert_eq!(
        patterns(&["image/jpeg"], &registry).as_deref(),
        Some("*.jpe;*.jpeg;*.jpg")
    );
    assert_eq!(patterns(&["text/x-a"], &registry).as_deref(), Some("*.a"));
}

#[test]
fn an_extension_that_makes_another_pattern_is_passed_over() {
    let mut registry = Registry::with(&[
        (".", "text/x-a"),
        (".a;*", "text/x-a"),
        (".*", "text/x-a"),
        (".a?", "text/x-a"),
        (".a\\b", "text/x-a"),
        (".a/b", "text/x-a"),
        (".a\0b", "text/x-a"),
        (".a\nb", "text/x-a"),
    ]);
    registry
        .keys
        .push((vec![0x2e, 0xd800], Some("text/x-a".into())));
    registry.keys.push((
        units(&format!(".{}", "a".repeat(MAX_KEY_UNITS))),
        Some("text/x-a".into()),
    ));
    assert!(Filter::of(&["text/x-a"], &registry).is_none());
    registry.database = vec![("text/x-a", units("*.exe"))];
    assert!(Filter::of(&["text/x-a"], &registry).is_none());
    registry.keys.push((units(".ok"), Some("text/x-a".into())));
    assert_eq!(patterns(&["text/x-a"], &registry).as_deref(), Some("*.ok"));
}

#[test]
fn keys_that_cannot_all_be_read_offer_every_file() {
    let mut registry = usual();
    registry.unreadable_at = Some(7);
    assert!(Filter::of(&["image/png"], &registry).is_none());
}

/// A registry with no end of keys, each a `.png`.
struct Endless(Cell<u32>);

impl Classes for Endless {
    fn key_at(&self, _index: u32) -> ClassKey {
        self.0.set(self.0.get() + 1);
        ClassKey::Named(units(".png"))
    }

    fn type_of(&self, _extension: &[u16]) -> Option<Zeroizing<String>> {
        Some(Zeroizing::new("image/png".into()))
    }

    fn extension_of(&self, _mime_type: &str) -> Option<Vec<u16>> {
        None
    }
}

#[test]
fn the_keys_looked_through_are_bounded() {
    let endless = Endless(Cell::new(0));
    assert!(Filter::of(&["image/png"], &endless).is_none());
    assert_eq!(endless.0.get(), MAX_CLASS_KEYS);
}

#[test]
fn a_filter_has_a_most_extensions() {
    let names: Vec<String> = (0..=MAX_FILTER_EXTENSIONS)
        .map(|at| format!(".x{at}"))
        .collect();
    let keys: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "a/b")).collect();
    let most = patterns(&["a/b"], &Registry::with(&keys[1..])).expect("the most extensions");
    assert_eq!(most.split(';').count(), MAX_FILTER_EXTENSIONS);
    assert!(Filter::of(&["a/b"], &Registry::with(&keys)).is_none());
}

#[test]
fn a_type_is_ascii_in_one_block() {
    let read = read_type(&units("application/x-Marker")).expect("a type");
    assert_eq!(read.as_str(), "application/x-Marker");
    assert_eq!(read.capacity(), read.len());
    for other in [vec![0x61, 0xd800], units("text/é"), units("text/📄")] {
        assert!(read_type(&other).is_none(), "{other:x?}");
    }
}
