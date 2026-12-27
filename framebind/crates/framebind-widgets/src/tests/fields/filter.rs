//! `TextField::accept` and `TextField::max_chars`, on the text field, the secret field and the
//! search field: core's edit filter (`BuildCx::set_edit_filter`) reached through the widget's
//! options.

use framebind_core::testing;
use framebind_core::{
    EditBuffer, ImeText, InputKind, Key, KeyEvent, Modifiers, PlatformRequest, Signal,
};
use framebind_test::heap;

use super::{Harness, MS, glyphs_in, harness};
use crate::{TextField, default_theme, search_field, secret_field, text_field};

/// The heap operations of a typed character in a plain field, the key event alone (the field's
/// handlers, effects and repaint included). Found by running the test once (127 before effect
/// and memo reruns kept their lists' room, 2026-12-17).
const PLAIN_KEY_OPS: u64 = 45;
/// The same for a hardware keyboard's key: it hides the caret's handle, so nothing of the handle runs.
const HARDWARE_KEY_OPS: u64 = 29;
/// The same in a field with `accept` and `max_chars` far from their limit: the filter adds none.
const FILTERED_KEY_OPS: u64 = PLAIN_KEY_OPS;

/// A digits-only field of at most `max` characters.
fn digits(field: TextField, max: usize) -> TextField {
    field.accept(|c| c.is_ascii_digit()).max_chars(max)
}

/// A focused field over `initial`, made by `make`.
fn focused(
    initial: EditBuffer,
    make: impl FnOnce(Signal<EditBuffer>) -> TextField + 'static,
) -> Harness {
    let mut h = harness(400.0, initial, make);
    h.tap(100.0, 24.0, 100);
    h.app.take_requests();
    h
}

fn key(c: char) -> KeyEvent {
    KeyEvent::new(Key::Char(c), Modifiers::default())
}

#[test]
fn a_digit_field_takes_digits_only() {
    let mut h = focused(EditBuffer::new(""), |b| {
        text_field(b).accept(|c| c.is_ascii_digit())
    });
    h.commit("a1b2");
    assert_eq!(h.text(), "12", "a commit keeps the digits");
    h.app.key_event(key('x'));
    h.app.key_event(key('3'));
    assert_eq!(h.text(), "123", "a typed key is refused or taken");
    assert!(h.app.paste("4c5"));
    assert_eq!(h.text(), "12345", "a paste keeps the digits");
}

#[test]
fn max_chars_cuts_a_paste() {
    let mut h = focused(EditBuffer::new("ab"), |b| text_field(b).max_chars(5));
    assert!(h.app.paste("123456"));
    assert_eq!(h.text(), "ab123", "the paste is cut at the room left");
    h.app.key_event(key('z'));
    assert_eq!(h.text(), "ab123", "a full field takes no key");
    h.commit("y");
    assert_eq!(h.text(), "ab123", "nor a commit");
}

#[test]
fn accept_and_max_chars_work_together() {
    let mut h = focused(EditBuffer::new(""), |b| digits(text_field(b), 4));
    assert!(h.app.paste("1a2b3c4d5"));
    assert_eq!(h.text(), "1234", "the digits, cut at 4");
}

#[test]
fn a_field_without_options_takes_everything() {
    let mut h = focused(EditBuffer::new(""), text_field);
    assert!(h.app.paste("1a2b3c4d5 and more"));
    assert_eq!(h.text(), "1a2b3c4d5 and more");
}

#[test]
fn a_filtered_secret_field_stays_masked() {
    let mut h = focused(EditBuffer::new_secret(), |b| digits(secret_field(b), 3));
    h.commit("1a2b3c4");
    assert_eq!(h.text(), "123");
    assert_eq!(h.app.ime_text(ImeText::Before(32)), Some("•••".into()));
    assert_eq!(
        h.app.input_config().map(|c| c.kind),
        Some(InputKind::Secret { revealed: false }),
        "the keyboard still asks for a secret"
    );
    let ink = default_theme(false).colors.on_surface;
    h.app.repaint_all();
    h.now += 16;
    let frame = h.app.frame(h.now * MS).expect("frame");
    let glyphs = glyphs_in(&testing::instances(&frame.scene).glyphs, ink);
    assert_eq!(glyphs.len(), 3, "one bullet for each digit kept");
    let copies = h.app.take_requests();
    assert!(
        !copies
            .iter()
            .any(|r| matches!(r, PlatformRequest::Copy { .. })),
        "nothing copied"
    );
}

#[test]
fn a_filtered_secret_buffer_is_secret_and_cut() {
    let mut h = focused(EditBuffer::new(""), |b| digits(secret_field(b), 3));
    assert!(h.app.paste("9x8y7z6"));
    assert_eq!(h.text(), "987");
    assert!(
        h.app.update({
            let b = h.buffer;
            move || b.with(EditBuffer::is_secret)
        }),
        "the field made its plain buffer secret"
    );
}

#[test]
fn a_search_field_takes_both_options() {
    let mut h = harness(400.0, EditBuffer::new(""), |b| {
        search_field(b).accept(|c| c.is_ascii_digit()).max_chars(3)
    });
    h.tap(120.0, 24.0, 100);
    h.app.take_requests();
    assert!(h.app.paste("1a2b3c4"));
    assert_eq!(h.text(), "123");
    h.app.key_event(key('x'));
    assert_eq!(h.text(), "123");
}

#[test]
fn a_multiline_field_filters_its_line_breaks() {
    let enter = || KeyEvent::new(Key::Enter, Modifiers::default());
    let mut h = focused(EditBuffer::new("abcd"), |b| {
        text_field(b).multiline(2, Some(5)).max_chars(5)
    });
    h.app
        .key_event(KeyEvent::new(Key::End, Modifiers::default()));
    assert!(h.app.key_event(enter()));
    assert_eq!(h.text(), "abcd\n", "a line break is a character");
    h.app.key_event(enter());
    assert_eq!(
        h.text(),
        "abcd\n",
        "the field is full: the next one is refused"
    );
    let mut h = focused(EditBuffer::new("12"), |b| {
        text_field(b)
            .multiline(2, Some(5))
            .accept(|c| c.is_ascii_digit())
    });
    h.app
        .key_event(KeyEvent::new(Key::End, Modifiers::default()));
    h.app.key_event(enter());
    assert_eq!(h.text(), "12", "accept sees the line break and refuses it");
    assert!(h.app.paste("3\n4"));
    assert_eq!(h.text(), "1234", "a pasted line break too");
}

#[test]
fn a_one_line_break_is_tested_as_a_space() {
    let mut h = focused(EditBuffer::new(""), |b| text_field(b).accept(|c| c != ' '));
    assert!(h.app.paste("a\nb"));
    assert_eq!(h.text(), "ab", "a space is refused, so its line break is");
    let mut h = focused(EditBuffer::new(""), |b| {
        text_field(b).accept(|c| c.is_ascii_lowercase() || c == ' ')
    });
    assert!(h.app.paste("a\nb"));
    assert_eq!(
        h.text(),
        "a b",
        "a space is accepted: the break becomes one"
    );
}

/// The heap operations of one typed character in a field made by `make`, after one has been
/// typed (so every kept buffer has its room).
fn key_ops(soft: bool, make: impl FnOnce(Signal<EditBuffer>) -> TextField + 'static) -> u64 {
    let key = |c| key(c).with_soft(soft);
    let mut h = focused(EditBuffer::new("12"), make);
    assert!(h.app.key_event(key('3')));
    h.app.take_requests();
    h.frames(1);
    let (taken, ops) = heap::count(|| h.app.key_event(key('4')));
    assert!(taken);
    assert_eq!(h.text(), "1234");
    ops
}

#[test]
fn a_filtered_key_costs_its_pinned_count() {
    for (soft, plain, filtered) in [
        (true, PLAIN_KEY_OPS, FILTERED_KEY_OPS),
        (false, HARDWARE_KEY_OPS, HARDWARE_KEY_OPS),
    ] {
        assert_eq!(key_ops(soft, text_field), plain, "a plain field");
        assert_eq!(
            key_ops(soft, |b| digits(text_field(b), 100)),
            filtered,
            "a filtered field costs the same: the filter allocates nothing"
        );
    }
}
