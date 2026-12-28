//! Dead keys: a held accent shown as composing text, and when it goes.

use super::*;

#[test]
fn a_held_accent_shows_as_composing_text_until_its_letter() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("a")), 1, 0));
    drain(&mut host);

    assert_eq!(press_acute(&mut host), DONE);
    assert_eq!(text_of(&mut host, buffer), "a´");
    assert_eq!(composing(&host), (Some((1, 2)), (2, 2)));
    let kinds: Vec<_> = drain(&mut host).into_iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [ime::REQUEST_SELECTION_CHANGED]);

    assert_eq!(host.key(KEYCODE_E, 0, 'e' as i32, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "aé");
    assert_eq!(composing(&host), (None, (2, 2)));
    assert_eq!(DONE.bits(), ime::KEY_HANDLED | ime::KEY_FRAME);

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

    press_acute(&mut host);
    assert!(
        host.key(ime::KEYCODE_A, ime::META_CTRL_ON, 0, false, false)
            .handled
    );
    assert_eq!(text_of(&mut host, buffer), "´´");
    assert_eq!(composing(&host), (None, (0, 2)));

    assert!(host.ime_edit(ime::OP_SET_SELECTION, None, 2, 2));
    press_acute(&mut host);
    assert_eq!(host.key(ime::KEYCODE_DEL, 0, 0, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "´´");
    assert_eq!(composing(&host), (None, (2, 2)));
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

    // The window lost the focus, as when the notification shade opens.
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

    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_SET_SELECTION, None, 0, 0));
    assert_eq!(text_of(&mut host, buffer), "ab´e´");
    assert_eq!(composing(&host), (None, (0, 0)));
    assert_eq!(host.accents.dead.held(), None);
    host.key(KEYCODE_E, 0, 'e' as i32, false, false);
    assert_eq!(text_of(&mut host, buffer), "eab´e´", "a plain e");

    press_acute(&mut host);
    host.back(framebind_host::host::BACK_STARTED, 0.0, 0);
    assert_eq!(text_of(&mut host, buffer), "eab´e´");
    assert_eq!(host.accents.dead.held(), None);

    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("x")), 1, 0));
    assert_eq!(text_of(&mut host, buffer), "exab´e´");
    assert_eq!(host.accents.dead.held(), None);

    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_BEGIN_BATCH, None, 0, 0));
    assert!(host.ime_edit(ime::OP_END_BATCH, None, 0, 0));
    host.key(KEYCODE_E, 0, 'e' as i32, false, false);
    assert_eq!(text_of(&mut host, buffer), "exéab´e´");
}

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

    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_FINISH_COMPOSING, None, 0, 0));
    assert_eq!(host.key(ime::KEYCODE_DEL, 0, 0, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "aé");
}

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

    press_acute(&mut host);
    assert!(host.ime_edit(ime::OP_FINISH_COMPOSING, None, 0, 0));
    assert!(host.ime_edit(ime::OP_COMPOSE_REGION, None, 0, 3));
    assert_eq!(host.key(ime::KEYCODE_DEL, 0, 0, false, false), DONE);
    assert_eq!(text_of(&mut host, buffer), "aé");
    assert_eq!(composing(&host), (Some((0, 2)), (2, 2)));
}

/// A secret's text cannot be read back, so its accent is found by place and length.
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

#[test]
fn a_held_accent_ends_when_app_code_rewrites_the_field_around_it() {
    for secret in [false, true] {
        let (mut host, _probe, buffer) = focused_field(secret);
        assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("ab")), 1, 0));
        press_acute(&mut host);
        assert!(host.ime_edit(ime::OP_FINISH_COMPOSING, None, 0, 0));
        assert_eq!(text_of(&mut host, buffer), "ab\u{b4}");
        // Same length, the accent still last, the caret after it.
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
