//! Dead-key tests: a held accent shown as composing text, and when it goes.

use super::*;

#[test]
fn a_held_accent_shows_as_composing_text_until_its_letter() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("a")), 1, 0));
    drain(&mut host);

    assert_eq!(press_acute(&mut host), DONE);
    assert_eq!(text_of(&mut host, buffer), "a´");
    assert_eq!(composing(&host), (Some((1, 2)), (2, 2)));
    // The keyboard hears of it as a selection change, never as a restart.
    let kinds: Vec<_> = drain(&mut host).into_iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [ime::REQUEST_SELECTION_CHANGED]);

    assert_eq!(host.key(KEYCODE_E, 0, 'e' as i32, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "aé");
    assert_eq!(composing(&host), (None, (2, 2)));
    assert_eq!(DONE.bits(), ime::KEY_HANDLED | ime::KEY_FRAME);

    // ´ ´ and ´ Space give the accent; ´ ` gives ´ and holds `, shown in its place.
    press_acute(&mut host);
    press_acute(&mut host);
    press_acute(&mut host);
    host.key(62, 0, ' ' as i32, false, false);
    assert_eq!(text_of(&mut host, buffer), "aé´´");
    press_acute(&mut host);
    assert_eq!(
        host.key(68, 0, ime::COMBINING_ACCENT | '`' as i32, false, false),
        DONE
    );
    assert_eq!(text_of(&mut host, buffer), "aé´´´`");
    assert_eq!(composing(&host), (Some((5, 6)), (6, 6)));
    host.key(KEYCODE_E, 0, 'e' as i32, false, false);
    assert_eq!(text_of(&mut host, buffer), "aé´´´è");
}

#[test]
fn a_key_after_a_held_accent_keeps_its_own_answer() {
    let (mut host, _probe, buffer) = focused_field(false);
    // Escape goes on to the platform (its fallback runs), but the accent went in first,
    // so a frame is still wanted.
    press_acute(&mut host);
    let escape = host.key(ime::KEYCODE_ESCAPE, 0, 0, false, false);
    assert_eq!(
        escape,
        KeyOutcome {
            handled: false,
            wanted: true
        }
    );
    assert_eq!(escape.bits(), ime::KEY_FRAME);
    assert_eq!(text_of(&mut host, buffer), "´");
    assert_eq!(composing(&host), (None, (1, 1)));

    // Ctrl+A: the accent, then the shortcut (select all).
    press_acute(&mut host);
    assert!(
        host.key(ime::KEYCODE_A, ime::META_CTRL_ON, 0, false, false)
            .handled
    );
    assert_eq!(text_of(&mut host, buffer), "´´");
    assert_eq!(composing(&host), (None, (0, 2)));

    // Backspace takes a held accent back and nothing else.
    assert!(host.ime_edit(ime::OP_SET_SELECTION, None, 2, 2));
    press_acute(&mut host);
    assert_eq!(host.key(ime::KEYCODE_DEL, 0, 0, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "´´");
    assert_eq!(composing(&host), (None, (2, 2)));
    // Ctrl+Backspace is another key: the accent goes in, then Ctrl+Backspace acts on the
    // text with it, as on "´´´" typed plainly.
    press_acute(&mut host);
    host.key(ime::KEYCODE_DEL, ime::META_CTRL_ON, 0, false, false);
    let (mut plain, _probe, plain_buffer) = focused_field(false);
    assert!(plain.ime_edit(ime::OP_COMMIT, Some(&utf16("´´´")), 1, 0));
    plain.key(ime::KEYCODE_DEL, ime::META_CTRL_ON, 0, false, false);
    assert_eq!(
        text_of(&mut host, buffer),
        text_of(&mut plain, plain_buffer)
    );
    assert_eq!(host.accents.dead.held(), None);
}

#[test]
fn a_held_accent_goes_when_the_caret_or_focus_may_move() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("ab")), 1, 0));

    // A touch Down takes it out.
    press_acute(&mut host);
    assert_eq!(text_of(&mut host, buffer), "ab´");
    host.touch(PointerSample::new(
        ACTION_DOWN,
        0,
        TOOL_TYPE_FINGER,
        1.0,
        1.0,
        1,
    ));
    host.touch(PointerSample::new(
        ACTION_UP,
        0,
        TOOL_TYPE_FINGER,
        1.0,
        1.0,
        2,
    ));
    assert_eq!(text_of(&mut host, buffer), "ab");
    assert_eq!(host.accents.dead.held(), None);

    // The Cancel that comes when the window loses the focus (the notification shade)
    // keeps it as typed, no longer held.
    press_acute(&mut host);
    host.touch(PointerSample::new(
        ACTION_CANCEL,
        0,
        TOOL_TYPE_FINGER,
        0.0,
        0.0,
        3,
    ));
    assert_eq!(text_of(&mut host, buffer), "ab´");
    assert_eq!(composing(&host), (None, (3, 3)));
    assert_eq!(host.accents.dead.held(), None);
    host.key(KEYCODE_E, 0, 'e' as i32, false, false);
    assert_eq!(text_of(&mut host, buffer), "ab´e", "a plain e");

    // The keyboard moves the caret: the accent stays as typed, as the keyboard saw it.
    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_SET_SELECTION, None, 0, 0));
    assert_eq!(text_of(&mut host, buffer), "ab´e´");
    assert_eq!(composing(&host), (None, (0, 0)));
    assert_eq!(host.accents.dead.held(), None);
    host.key(KEYCODE_E, 0, 'e' as i32, false, false);
    assert_eq!(text_of(&mut host, buffer), "eab´e´", "a plain e");

    // A back gesture takes it out.
    press_acute(&mut host);
    host.back(framebind_host::host::BACK_STARTED, 0.0, 0);
    assert_eq!(text_of(&mut host, buffer), "eab´e´");
    assert_eq!(host.accents.dead.held(), None);

    // A keyboard commit replaces it (it is the composition the keyboard was told of).
    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("x")), 1, 0));
    assert_eq!(text_of(&mut host, buffer), "exab´e´");
    assert_eq!(host.accents.dead.held(), None);

    // Batches leave it held.
    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_BEGIN_BATCH, None, 0, 0));
    assert!(host.ime_edit(ime::OP_END_BATCH, None, 0, 0));
    host.key(KEYCODE_E, 0, 'e' as i32, false, false);
    assert_eq!(text_of(&mut host, buffer), "exéab´e´");
}

/// A keyboard computes its offsets against the text it sees, accent included: its
/// Backspace (`deleteSurroundingText(1, 0)`) takes the accent, and only the accent.
#[test]
fn keyboard_backspace_over_a_held_accent_takes_only_the_accent() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("ab")), 1, 0));
    press_acute(&mut host);
    assert_eq!(text_of(&mut host, buffer), "ab´");
    assert!(host.ime_edit(ime::OP_DELETE_SURROUNDING, None, 1, 0));
    assert_eq!(text_of(&mut host, buffer), "ab");
    assert_eq!(host.accents.dead.held(), None);
    assert_eq!(composing(&host), (None, (2, 2)));
}

/// A keyboard that finishes every composition it did not start (as some do on a
/// selection change) leaves the accent held: the next letter still combines with it.
#[test]
fn a_held_accent_survives_the_keyboard_finishing_its_composition() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("a")), 1, 0));
    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_FINISH_COMPOSING, None, 0, 0));
    assert_eq!(text_of(&mut host, buffer), "a´");
    assert_eq!(host.accents.dead.held(), Some('´'));
    assert_eq!(host.key(KEYCODE_E, 0, 'e' as i32, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "aé");
    assert_eq!(composing(&host), (None, (2, 2)));

    // And Backspace still takes it back.
    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_FINISH_COMPOSING, None, 0, 0));
    assert_eq!(host.key(ime::KEYCODE_DEL, 0, 0, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "aé");
}

/// App code that rewrites the field (same length, caret at the same offset) while an
/// accent is held after the keyboard finished it: the accent is gone, so the next e is
/// plain and the new text is left alone.
#[test]
fn a_held_accent_ends_when_app_code_rewrites_the_field() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("ab")), 1, 0));
    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_FINISH_COMPOSING, None, 0, 0));
    host.core
        .app
        .update(|| buffer.update(|b| b.set_text("xyz")));
    assert_eq!(composing(&host), (None, (3, 3)));
    host.key(KEYCODE_E, 0, 'e' as i32, false, false);
    assert_eq!(text_of(&mut host, buffer), "xyze");
    assert_eq!(host.accents.dead.held(), None);
}

/// Gboard and others mark the word before the caret as composing after a selection
/// change: the accent, finished, then inside the keyboard's region, still combines, and
/// the keyboard's region comes back around the result.
#[test]
fn a_held_accent_combines_inside_a_keyboards_composing_region() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("a")), 1, 0));
    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_FINISH_COMPOSING, None, 0, 0));
    assert!(host.ime_edit(ime::OP_COMPOSE_REGION, None, 0, 2));
    assert_eq!(composing(&host), (Some((0, 2)), (2, 2)));
    assert_eq!(host.key(KEYCODE_E, 0, 'e' as i32, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "aé");
    assert_eq!(composing(&host), (Some((0, 2)), (2, 2)));

    // Backspace takes the accent back the same way, and the region shrinks with it.
    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_FINISH_COMPOSING, None, 0, 0));
    assert!(host.ime_edit(ime::OP_COMPOSE_REGION, None, 0, 3));
    assert_eq!(host.key(ime::KEYCODE_DEL, 0, 0, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "aé");
    assert_eq!(composing(&host), (Some((0, 2)), (2, 2)));
}

/// A secret's text never comes back (bullets), so its held accent is checked by place and
/// length alone, and still combines.
#[test]
fn a_held_accent_combines_in_a_secret_field() {
    let (mut host, _probe, buffer) = focused_field(true);
    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_FINISH_COMPOSING, None, 0, 0));
    assert_eq!(host.key(KEYCODE_E, 0, 'e' as i32, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "é");
}

#[test]
fn a_dead_key_with_no_field_is_left_to_the_platform() {
    let (mut host, _probe, _) = attached();
    assert_eq!(
        press_acute(&mut host),
        KeyOutcome {
            handled: false,
            wanted: false
        }
    );
    assert_eq!(host.accents.dead.held(), None);
}

/// The same-length, same-caret rewrite H's check could not see: a secret's text never
/// comes back, and a plain field rewritten around the accent keeps it before the caret.
#[test]
fn a_held_accent_ends_when_app_code_rewrites_the_field_around_it() {
    for secret in [false, true] {
        let (mut host, _probe, buffer) = focused_field(secret);
        assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("ab")), 1, 0));
        press_acute(&mut host);
        assert!(host.ime_edit(ime::OP_FINISH_COMPOSING, None, 0, 0));
        assert_eq!(text_of(&mut host, buffer), "ab\u{b4}");
        // Rewritten to the same length, the accent still last, the caret after it.
        host.core
            .app
            .update(|| buffer.update(|b| b.set_text("xy\u{b4}")));
        assert_eq!(composing(&host), (None, (3, 3)));
        host.key(KEYCODE_E, 0, 'e' as i32, false, false);
        assert_eq!(
            text_of(&mut host, buffer),
            "xy\u{b4}e",
            "secret: {secret}: the app's text is left alone"
        );
        assert_eq!(host.accents.dead.held(), None);
    }
}
