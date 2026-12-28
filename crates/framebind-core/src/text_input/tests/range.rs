//! `ImeText::Range`: the text between two UTF-16 offsets. A secret gives one bullet per unit.

use framebind_text::EditBuffer;

use super::{Fields, fields};
use crate::{ImeText, InputKind};

const HIDDEN: InputKind = InputKind::Secret { revealed: false };
const REVEALED: InputKind = InputKind::Secret { revealed: true };

fn range(f: &Fields, start: usize, end: usize) -> Option<String> {
    f.app.ime_text(ImeText::Range { start, end })
}

#[test]
fn range_answers_the_fields_text() {
    let mut f = fields(EditBuffer::new("h\u{e9}llo \u{1F44D}!"), InputKind::Text);
    f.focus_a();
    assert_eq!(range(&f, 0, 2).as_deref(), Some("h\u{e9}"));
    assert_eq!(range(&f, 6, 8).as_deref(), Some("\u{1F44D}"));
    assert_eq!(range(&f, 0, 9).as_deref(), Some("h\u{e9}llo \u{1F44D}!"));
    assert_eq!(range(&f, 3, 3).as_deref(), Some(""));
    assert_eq!(range(&f, 1, 3).as_deref(), Some("\u{e9}l"));
}

#[test]
fn range_past_the_end_is_clamped() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    assert_eq!(range(&f, 1, 100).as_deref(), Some("bc"));
    assert_eq!(range(&f, 50, 100).as_deref(), Some(""));
    assert_eq!(range(&f, 0, usize::MAX).as_deref(), Some("abc"));
}

#[test]
fn a_reversed_range_is_empty() {
    let mut f = fields(EditBuffer::new("abc"), InputKind::Text);
    f.focus_a();
    assert_eq!(range(&f, 3, 1).as_deref(), Some(""));
}

#[test]
fn a_secret_range_answers_bullets() {
    // A secret kind over a plain buffer, and a plain kind over a secret buffer.
    for kind in [HIDDEN, REVEALED] {
        let mut f = fields(EditBuffer::new("hunter2"), kind);
        f.focus_a();
        assert_eq!(
            range(&f, 0, 3).as_deref(),
            Some("\u{2022}".repeat(3).as_str())
        );
        assert_eq!(
            range(&f, 2, 100).as_deref(),
            Some("\u{2022}".repeat(5).as_str())
        );
    }
    let mut secret = EditBuffer::new_secret();
    secret.insert("hunter2");
    let mut f = fields(secret, InputKind::Text);
    f.focus_a();
    assert_eq!(
        range(&f, 0, 7).as_deref(),
        Some("\u{2022}".repeat(7).as_str())
    );
    // A surrogate pair is two units.
    let mut pair = EditBuffer::new_secret();
    pair.insert("\u{1F44D}x");
    let mut f = fields(pair, REVEALED);
    f.focus_a();
    assert_eq!(
        range(&f, 0, 3).as_deref(),
        Some("\u{2022}".repeat(3).as_str())
    );
}

#[test]
fn a_plain_value_written_late_still_answers_bullets() {
    // The app wrote a plain buffer since the last flush, so it is not a secret one yet.
    let mut f = fields(EditBuffer::new("hunter2"), HIDDEN);
    f.focus_a();
    let buffer = f.a.buffer;
    f.app
        .write_without_flush(|| buffer.set(EditBuffer::new("abcdef")));
    assert_eq!(
        range(&f, 0, 4).as_deref(),
        Some("\u{2022}".repeat(4).as_str())
    );
}

#[test]
fn range_without_a_field_is_none() {
    let f = fields(EditBuffer::new("abc"), InputKind::Text);
    assert_eq!(range(&f, 0, 2), None);
}
