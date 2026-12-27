//! The text input connection through the exports, on the gallery's Fields page: the requests the
//! app queues, the editor's traits, the edits a text system makes, and what a typed secret
//! leaves behind.

use std::ptr::{NonNull, null, null_mut};

use framebind_core::ImeEdit;
use framebind_host::utf16::MAX_TEXT_UNITS;

use super::*;
use crate::codes::{
    self, CAPITALIZE_WORDS, EDIT_ACTION, EDIT_BEGIN_BATCH, EDIT_COMMIT, EDIT_COMPOSE,
    EDIT_END_BATCH, EDIT_FINISH_COMPOSING, EDIT_MENU, EDIT_RESET, EDIT_SET_SELECTION,
    EDITOR_MULTILINE, EDITOR_NO_SUGGESTIONS, EDITOR_NO_WRITING_TOOLS, EDITOR_SECURE, KEY_BACKSPACE,
    KEY_CHARACTER, KEY_ENTER, KEY_ESCAPE, KEY_FRAME, KEY_HANDLED, KEY_LEFT, KEY_TAB,
    KEYBOARD_ASCII, KEYBOARD_DEFAULT, KEYBOARD_EMAIL, MENU_COPY, MENU_SELECT_ALL, REQUEST_COPY,
    REQUEST_HIDE_KEYBOARD, REQUEST_RESTART_INPUT, REQUEST_SELECTION_CHANGED, REQUEST_START_INPUT,
    REQUEST_TRAITS_CHANGED, RETURN_DONE, RETURN_NEXT,
};
use crate::ime::{WireEditorInfo, WireRequest, wipes};

const TAKEN: i32 = KEY_HANDLED | KEY_FRAME;

fn blank_request() -> WireRequest {
    WireRequest {
        kind: -1,
        flags: 0,
        numbers: [0; 4],
        text_units: 0,
    }
}

/// The oldest request the host holds, through the export.
fn take(host: i64) -> Option<WireRequest> {
    let mut out = blank_request();
    // SAFETY: `out` is a live, aligned `WireRequest` for the call.
    unsafe { framebind_host_take_request(host, &mut out) }.then_some(out)
}

pub(super) fn take_all(host: i64) -> Vec<WireRequest> {
    std::iter::from_fn(|| take(host)).collect()
}

/// Takes every request through the export, as the shell does. Not `keys.rs`'s `drain_requests`,
/// which takes them through the core and so skips the traits the host remembers.
fn drain(host: i64) {
    take_all(host);
}

/// The requests of `kind` among `requests`.
pub(super) fn of_kind(requests: &[WireRequest], kind: i32) -> Vec<WireRequest> {
    requests
        .iter()
        .copied()
        .filter(|r| r.kind == kind)
        .collect()
}

pub(super) fn info(host: i64) -> Option<WireEditorInfo> {
    let mut out = WireEditorInfo {
        keyboard: -1,
        return_key: -1,
        capitalize: -1,
        flags: 0,
        selection_start: -1,
        selection_end: -1,
        composing_start: -1,
        composing_end: -1,
        len_utf16: -1,
    };
    // SAFETY: `out` is a live, aligned `WireEditorInfo` for the call.
    unsafe { framebind_host_editor_info(host, &mut out) }.then_some(out)
}

/// One edit through the export, with `text` as UTF-16 (a null pointer for no text).
pub(super) fn send(host: i64, op: i32, text: &str, a: i64, b: i64) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    let pointer = if units.is_empty() {
        null()
    } else {
        units.as_ptr()
    };
    // SAFETY: the pointer is null with length 0, or the start of `units`, live for the call.
    unsafe { framebind_host_ime_edit(host, op, pointer, units.len(), a, b) }
}

/// One replacement through the export, with `text` as UTF-16.
fn replace(host: i64, op: i32, text: &str, range: (i64, i64), select: (i64, i64)) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    let (from, len) = (units.as_ptr(), units.len());
    // SAFETY: the pointer is the start of `units`, live for the call, with its length.
    unsafe { framebind_host_ime_replace(host, op, from, len, range.0, range.1, select.0, select.1) }
}

pub(super) fn commit(host: i64, text: &str) -> bool {
    send(host, EDIT_COMMIT, text, 1, 0)
}

/// What the traits of the focused field are, as the shell reads them.
fn traits(host: i64) -> (i32, i32, i32, u32) {
    let held = info(host).expect("a field has the focus");
    (held.keyboard, held.return_key, held.capitalize, held.flags)
}

/// The Fields page with the Password field focused, through the Next action twice.
pub(super) fn password_focused() -> (i64, Clock) {
    let (host, mut clock) = name_focused();
    for _ in 0..2 {
        assert!(send(host, EDIT_ACTION, "", i64::from(RETURN_NEXT), 0));
        settle(host, &mut clock);
    }
    (host, clock)
}

/// A host's answers to a handle that names no host, for the two zero-handle tests.
pub(super) fn refuses_a_handle_that_names_no_host(host: i64) {
    assert!(take(host).is_none());
    assert!(info(host).is_none());
    assert_eq!(framebind_host_content_type(host), codes::CONTENT_NONE);
    assert!(!send(host, EDIT_COMMIT, "a", 1, 0));
    assert!(!send(host, EDIT_RESET, "", 0, 0));
    assert!(!replace(host, EDIT_COMMIT, "a", (-1, -1), (-1, -1)));
    let mut units = [0_u16; 4];
    // SAFETY: `units` is live for the call, with the capacity given.
    assert_eq!(
        unsafe { framebind_host_request_text(host, units.as_mut_ptr(), units.len()) },
        -1
    );
}

#[test]
fn a_tap_on_name_starts_input() {
    let (host, mut clock) = fields_host();
    assert!(take(host).is_none(), "nothing is queued before the tap");
    click(host, &mut clock, "Name");
    let starts = of_kind(&take_all(host), REQUEST_START_INPUT);
    assert_eq!(starts.len(), 1, "one start of input");
    assert_ne!(starts[0].flags & REQUEST_TRAITS_CHANGED, 0);
    assert_eq!(
        starts[0].numbers,
        [0, 0, -1, -1],
        "an empty field, no composing"
    );
    let held = info(host).expect("the Name field has the focus");
    assert_eq!(held.keyboard, KEYBOARD_DEFAULT);
    assert_eq!(held.return_key, RETURN_NEXT);
    assert_eq!(held.capitalize, CAPITALIZE_WORDS);
    assert_eq!(held.flags & (EDITOR_SECURE | EDITOR_MULTILINE), 0);
    assert_eq!(held.len_utf16, 0);
    assert_eq!((held.composing_start, held.composing_end), (-1, -1));
    framebind_host_destroy(host);
}

#[test]
fn typing_reaches_the_field() {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "abc"));
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "abc");
    let held = info(host).expect("a field has the focus");
    assert_eq!((held.selection_start, held.selection_end), (3, 3));
    assert_eq!(held.len_utf16, 3);
    framebind_host_destroy(host);
}

#[test]
fn marked_text_composes_then_commits() {
    let (host, mut clock) = name_focused();
    drain(host);
    let changes = |host| {
        let requests = take_all(host);
        assert_eq!(requests.len(), 1, "one change per edit");
        assert_eq!(requests[0].kind, REQUEST_SELECTION_CHANGED);
        requests[0].numbers
    };
    assert!(send(host, EDIT_COMPOSE, "k", 1, 0));
    assert_eq!(
        changes(host),
        [1, 1, 0, 1],
        "the caret after the marked text"
    );
    assert!(send(host, EDIT_COMPOSE, "か", 1, 0));
    assert_eq!(
        changes(host),
        [1, 1, 0, 1],
        "replaced, still one unit marked"
    );
    assert!(send(host, EDIT_FINISH_COMPOSING, "", 0, 0));
    assert_eq!(
        changes(host),
        [1, 1, -1, -1],
        "committed: no composing range"
    );
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "か");
    framebind_host_destroy(host);
}

#[test]
fn a_reset_queues_nothing_and_rests() {
    // The drain sends a reset on every start and restart, and runs after every frame: a reset
    // that queued a restart would loop the shell and never let it rest.
    for composing in [false, true] {
        let (host, mut clock) = name_focused();
        if composing {
            assert!(send(host, EDIT_COMPOSE, "ni", 1, 0));
        }
        drain(host);
        settle(host, &mut clock);
        assert!(send(host, EDIT_RESET, "", 0, 0));
        settle(host, &mut clock);
        assert!(take_all(host).is_empty(), "composing {composing}");
        assert!(
            !framebind_host_frame(host, clock.next()),
            "composing {composing}"
        );
        assert_eq!(
            info(host).expect("focused").composing_start,
            -1,
            "reset ends a composition"
        );
        framebind_host_destroy(host);
    }
}

#[test]
fn an_empty_compose_cancels_the_composition() {
    let (host, mut clock) = name_focused();
    assert!(send(host, EDIT_COMPOSE, "ni", 1, 0));
    // The input method cancels with empty text, which Swift sends as a null pointer.
    assert!(send(host, EDIT_COMPOSE, "", 1, 0));
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "");
    assert_eq!(info(host).expect("focused").composing_start, -1);
    framebind_host_destroy(host);
}

#[test]
fn return_runs_the_next_action() {
    let (host, mut clock) = name_focused();
    drain(host);
    assert!(send(host, EDIT_ACTION, "", i64::from(RETURN_NEXT), 0));
    settle(host, &mut clock);
    assert_eq!(focused_label(host).as_deref(), Some("Email"));
    let starts = of_kind(&take_all(host), REQUEST_START_INPUT);
    assert_eq!(starts.len(), 1, "a start of input for the email");
    framebind_host_destroy(host);
}

#[test]
fn next_into_the_password_reloads_the_traits() {
    let (host, mut clock) = name_focused();
    drain(host);
    let secret = EDITOR_SECURE | EDITOR_NO_SUGGESTIONS | EDITOR_NO_WRITING_TOOLS;
    let mut keyboards = Vec::new();
    for _ in 0..2 {
        assert!(send(host, EDIT_ACTION, "", i64::from(RETURN_NEXT), 0));
        settle(host, &mut clock);
        let starts = of_kind(&take_all(host), REQUEST_START_INPUT);
        assert_eq!(starts.len(), 1);
        assert_ne!(
            starts[0].flags & REQUEST_TRAITS_CHANGED,
            0,
            "the traits changed"
        );
        keyboards.push(traits(host).0);
    }
    assert_eq!(keyboards, [KEYBOARD_EMAIL, KEYBOARD_ASCII]);
    let held = info(host).expect("the password has the focus");
    assert_eq!(held.flags, secret);
    assert_eq!(held.return_key, RETURN_DONE);
    framebind_host_destroy(host);
}

#[test]
fn the_content_type_follows_the_focused_field() {
    let (host, mut clock) = name_focused();
    assert_eq!(framebind_host_content_type(host), codes::CONTENT_NONE);
    for wanted in [codes::CONTENT_USERNAME, codes::CONTENT_PASSWORD] {
        assert!(send(host, EDIT_ACTION, "", i64::from(RETURN_NEXT), 0));
        settle(host, &mut clock);
        assert_eq!(framebind_host_content_type(host), wanted);
    }
    framebind_host_destroy(host);
}

#[test]
fn a_reveal_keeps_the_traits() {
    let (host, mut clock) = password_focused();
    drain(host);
    let before = traits(host);
    click(host, &mut clock, "Show password");
    for request in take_all(host) {
        if request.kind == REQUEST_RESTART_INPUT {
            assert_eq!(
                request.flags & REQUEST_TRAITS_CHANGED,
                0,
                "a reveal changes no trait"
            );
        }
    }
    assert_eq!(traits(host), before, "secure entry stays on");
    assert_ne!(traits(host).3 & EDITOR_SECURE, 0);
    framebind_host_destroy(host);
}

#[test]
fn backspace_through_the_key_export_deletes() {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "ab"));
    // The text system's `deleteBackward`: a soft Backspace.
    assert_eq!(
        framebind_host_key(host, KEY_BACKSPACE, 0, 0, false, true),
        TAKEN
    );
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "a");
    framebind_host_destroy(host);
}

#[test]
fn keys_pass_on_while_composing() {
    let (host, mut clock) = name_focused();
    assert!(send(host, EDIT_COMPOSE, "ni", 1, 0));
    let before = info(host).expect("focused");
    for code in [KEY_LEFT, KEY_ENTER, KEY_BACKSPACE, KEY_TAB] {
        assert_eq!(
            framebind_host_key(host, code, 0, 0, false, false),
            0,
            "key {code}"
        );
    }
    assert_eq!(
        framebind_host_key(host, KEY_CHARACTER, u32::from(' '), 0, false, false),
        0
    );
    settle(host, &mut clock);
    let after = info(host).expect("focused");
    assert_eq!(field_text(host, "Name"), "ni");
    assert_eq!(
        (
            after.composing_start,
            after.composing_end,
            after.selection_end
        ),
        (
            before.composing_start,
            before.composing_end,
            before.selection_end
        )
    );
    assert_eq!((after.composing_start, after.composing_end), (0, 2));
    framebind_host_destroy(host);
}

#[test]
fn escape_while_composing_passes_on() {
    let (host, mut clock) = name_focused();
    assert!(send(host, EDIT_COMPOSE, "ni", 1, 0));
    assert_eq!(framebind_host_key(host, KEY_ESCAPE, 0, 0, false, false), 0);
    settle(host, &mut clock);
    assert!(framebind_host_can_go_back(host), "Fields is still open");
    assert_eq!(focused_label(host).as_deref(), Some("Name"));
    framebind_host_destroy(host);
}

#[test]
fn a_soft_backspace_works_while_composing() {
    let (host, mut clock) = name_focused();
    assert!(send(host, EDIT_COMPOSE, "ni", 1, 0));
    assert_eq!(
        framebind_host_key(host, KEY_BACKSPACE, 0, 0, false, true),
        TAKEN
    );
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "n");
    framebind_host_destroy(host);
}

#[test]
fn menu_select_all_selects() {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "abc"));
    assert!(send(host, EDIT_MENU, "", i64::from(MENU_SELECT_ALL), 0));
    settle(host, &mut clock);
    let held = info(host).expect("focused");
    assert_eq!((held.selection_start, held.selection_end), (0, 3));
    framebind_host_destroy(host);
}

#[test]
fn a_batch_replaces_a_range() {
    // `replace(_:withText:)`: begin, select, commit, end.
    let (host, mut clock) = name_focused();
    assert!(commit(host, "abcd"));
    assert!(send(host, EDIT_BEGIN_BATCH, "", 0, 0));
    assert!(send(host, EDIT_SET_SELECTION, "", 1, 3));
    assert!(commit(host, "X"));
    assert!(send(host, EDIT_END_BATCH, "", 0, 0));
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "aXd");
    framebind_host_destroy(host);
}

#[test]
fn hide_keyboard_follows_the_focus_leaving() {
    // Done gives the password's focus up (a tap on a label or a blank place leaves it where it is).
    let (host, mut clock) = password_focused();
    drain(host);
    assert!(send(host, EDIT_ACTION, "", i64::from(RETURN_DONE), 0));
    settle(host, &mut clock);
    let hides = of_kind(&take_all(host), REQUEST_HIDE_KEYBOARD);
    assert_eq!(hides.len(), 1, "the focus left the text inputs");
    assert!(info(host).is_none());
    framebind_host_destroy(host);
}

#[test]
fn a_copy_request_hands_its_text_over_once() {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "abc"));
    assert!(send(host, EDIT_MENU, "", i64::from(MENU_SELECT_ALL), 0));
    drain(host);
    assert!(send(host, EDIT_MENU, "", i64::from(MENU_COPY), 0));
    settle(host, &mut clock);
    let copies = of_kind(&take_all_keeping_copy(host), REQUEST_COPY);
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].numbers[0], 0, "not sensitive");
    assert_eq!(copies[0].text_units, 3);
    let mut units = [0_u16; 8];
    // SAFETY: `units` is live for the call, with the capacity given.
    let written = unsafe { framebind_host_request_text(host, units.as_mut_ptr(), units.len()) };
    assert_eq!(written, 3);
    assert_eq!(
        String::from_utf16(&units[..3]).expect("valid UTF-16"),
        "abc"
    );
    // SAFETY: as above.
    let again = unsafe { framebind_host_request_text(host, units.as_mut_ptr(), units.len()) };
    assert_eq!(again, -1, "Rust's copy was wiped by the first call");
    framebind_host_destroy(host);
}

/// Takes requests up to and including the first copy, so the copy stays held for its text.
pub(super) fn take_all_keeping_copy(host: i64) -> Vec<WireRequest> {
    let mut taken = Vec::new();
    while let Some(request) = take(host) {
        let is_copy = request.kind == REQUEST_COPY;
        taken.push(request);
        if is_copy {
            break;
        }
    }
    taken
}

/// Gets the field's text copied and the copy taken, and leaves it held.
fn held_copy() -> (i64, Clock, WireRequest) {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "abc"));
    assert!(send(host, EDIT_MENU, "", i64::from(MENU_SELECT_ALL), 0));
    drain(host);
    assert!(send(host, EDIT_MENU, "", i64::from(MENU_COPY), 0));
    settle(host, &mut clock);
    let copy = take_all_keeping_copy(host)
        .into_iter()
        .find(|r| r.kind == REQUEST_COPY)
        .expect("a copy request");
    (host, clock, copy)
}

#[test]
fn request_text_refuses_a_null_out_with_capacity() {
    let (host, _clock, _copy) = held_copy();
    // SAFETY: a null `out` is the case under test; nothing is written.
    assert_eq!(
        unsafe { framebind_host_request_text(host, null_mut(), 8) },
        -1
    );
    let mut units = [0_u16; 3];
    // SAFETY: `units` is live for the call, with the capacity given.
    let written = unsafe { framebind_host_request_text(host, units.as_mut_ptr(), 3) };
    assert_eq!(written, 3, "the copy stayed after the refusal");
    framebind_host_destroy(host);
}

#[test]
fn request_text_refuses_a_short_buffer() {
    let (host, _clock, _copy) = held_copy();
    let mut units = [0xFFFF_u16; 3];
    // SAFETY: `units` is live for the call, with the capacity given.
    assert_eq!(
        unsafe { framebind_host_request_text(host, units.as_mut_ptr(), 2) },
        -1
    );
    assert_eq!(units, [0xFFFF; 3], "nothing was written");
    // SAFETY: as above.
    assert_eq!(
        unsafe { framebind_host_request_text(host, units.as_mut_ptr(), 3) },
        3
    );
    framebind_host_destroy(host);
}

#[test]
fn request_text_refuses_a_misaligned_buffer() {
    let (host, _clock, _copy) = held_copy();
    let mut bytes = [0_u8; 16];
    // SAFETY: the pointer stays inside `bytes`; it is odd, so it is misaligned for `u16`.
    let odd = unsafe { bytes.as_mut_ptr().add(1) }.cast::<u16>();
    // SAFETY: a misaligned `out` is the case under test; nothing is written.
    assert_eq!(unsafe { framebind_host_request_text(host, odd, 4) }, -1);
    assert_eq!(bytes, [0; 16]);
    framebind_host_destroy(host);
}

#[test]
fn the_next_take_wipes_a_held_copy() {
    let (host, _clock, _copy) = held_copy();
    let before = wipes();
    assert!(take(host).is_none(), "nothing else is queued");
    assert_eq!(wipes() - before, 1, "the held copy was wiped");
    let mut units = [0_u16; 8];
    // SAFETY: `units` is live for the call, with the capacity given.
    assert_eq!(
        unsafe { framebind_host_request_text(host, units.as_mut_ptr(), 8) },
        -1
    );
    framebind_host_destroy(host);
}

#[test]
fn a_destroyed_host_wipes_a_held_copy() {
    let (host, _clock, _copy) = held_copy();
    let before = wipes();
    framebind_host_destroy(host);
    assert_eq!(wipes() - before, 1);
}

#[test]
fn requests_refuse_a_null_out() {
    let (host, _clock) = name_focused();
    // SAFETY: a null `out` is the case under test; nothing is written.
    assert!(!unsafe { framebind_host_take_request(host, null_mut()) });
    assert!(take(host).is_some(), "the request was not taken");
    framebind_host_destroy(host);
}

#[test]
fn a_misaligned_out_is_refused() {
    let (host, _clock) = name_focused();
    let mut bytes = [0_u8; 128];
    // SAFETY: the pointer stays inside `bytes`; it is odd, so it is misaligned.
    let odd = unsafe { bytes.as_mut_ptr().add(1) };
    // SAFETY: a misaligned `out` is the case under test; nothing is written.
    assert!(!unsafe { framebind_host_take_request(host, odd.cast()) });
    // SAFETY: as above.
    assert!(!unsafe { framebind_host_editor_info(host, odd.cast()) });
    assert_eq!(bytes, [0; 128]);
    assert!(take(host).is_some(), "the request was not taken");
    framebind_host_destroy(host);
}

#[test]
fn editor_info_refuses_a_null_out() {
    let (host, _clock) = name_focused();
    // SAFETY: a null `out` is the case under test; nothing is written.
    assert!(!unsafe { framebind_host_editor_info(host, null_mut()) });
    assert!(info(host).is_some());
    framebind_host_destroy(host);
}

#[test]
fn editor_info_needs_a_focused_field() {
    let (host, _clock) = fields_host();
    assert!(info(host).is_none(), "no field has the focus");
    framebind_host_destroy(host);
}

/// The state an edit that is refused must leave alone: the text, the selection and whether a
/// frame is owed.
fn snapshot(host: i64) -> (String, i64, i64, bool) {
    let held = info(host).expect("a field has the focus");
    (
        field_text(host, "Name"),
        held.selection_start,
        held.selection_end,
        frame_due(host),
    )
}

#[test]
fn edit_refuses_bad_values() {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "abcd"));
    settle(host, &mut clock);
    let before = snapshot(host);
    let ok = [0x61_u16];
    let lone = [0xD800_u16];
    let raw = |op: i32, units: *const u16, len: usize, a: i64, b: i64| {
        // SAFETY: each caller passes null with a length (refused unread), a pointer to a live
        // array with its length, or a dangling aligned pointer with a length over the cap
        // (refused before any read).
        unsafe { framebind_host_ime_edit(host, op, units, len, a, b) }
    };
    for op in [2, 4, 5, 12, -1, 99, i32::MAX, i32::MIN] {
        assert!(!raw(op, ok.as_ptr(), 1, 1, 0), "op {op}");
    }
    // Null with a length, for every op.
    for op in [
        EDIT_COMMIT,
        EDIT_COMPOSE,
        EDIT_FINISH_COMPOSING,
        EDIT_SET_SELECTION,
        EDIT_RESET,
    ] {
        assert!(!raw(op, null(), 1, 1, 0), "null with a length, op {op}");
    }
    // Over the cap, whichever op.
    let dangling = NonNull::<u16>::dangling().as_ptr().cast_const();
    for op in [EDIT_COMMIT, EDIT_COMPOSE, EDIT_BEGIN_BATCH] {
        assert!(
            !raw(op, dangling, MAX_TEXT_UNITS + 1, 1, 0),
            "over the cap, op {op}"
        );
        assert!(
            !raw(op, dangling, usize::MAX, 1, 0),
            "a huge length, op {op}"
        );
    }
    for op in [EDIT_COMMIT, EDIT_COMPOSE] {
        assert!(
            !raw(op, lone.as_ptr(), 1, 1, 0),
            "a lone surrogate, op {op}"
        );
        assert!(
            !raw(op, ok.as_ptr(), 1, i64::from(i32::MAX) + 1, 0),
            "cursor, op {op}"
        );
        assert!(!raw(op, null(), 0, i64::MIN, 0), "cursor, op {op}");
    }
    for (a, b) in [(-1, 2), (1, -2), (3, 2), (i64::MIN, 0)] {
        assert!(
            !raw(EDIT_SET_SELECTION, null(), 0, a, b),
            "selection {a} {b}"
        );
    }
    for bad in [-1, 6, 100, i64::MAX] {
        assert!(!raw(EDIT_ACTION, null(), 0, bad, 0), "action {bad}");
    }
    for bad in [-1, 4, 100, i64::MAX] {
        assert!(!raw(EDIT_MENU, null(), 0, bad, 0), "menu {bad}");
    }
    // A misaligned pointer.
    let bytes = [0_u8; 8];
    // SAFETY: the pointer stays inside `bytes`; it is odd, so it is misaligned for `u16`.
    let odd = unsafe { bytes.as_ptr().add(1) }.cast::<u16>();
    assert!(!raw(EDIT_COMMIT, odd, 2, 1, 0), "a misaligned pointer");
    assert_eq!(snapshot(host), before, "a refused call changes nothing");
    framebind_host_destroy(host);
}

#[test]
fn a_replacement_goes_in_whole() {
    const NONE: (i64, i64) = (-1, -1);
    let (host, mut clock) = name_focused();
    assert!(replace(host, EDIT_COMMIT, "abcd", NONE, NONE));
    assert!(replace(host, EDIT_COMMIT, "XY", (1, 2), NONE));
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "aXYcd");
    drain(host);
    assert!(replace(host, EDIT_COMPOSE, "kana", (0, 1), (1, 3)));
    let changes = of_kind(&take_all(host), REQUEST_SELECTION_CHANGED);
    assert_eq!(changes.len(), 1, "one batch, one report");
    assert_eq!(changes[0].numbers, [1, 3, 0, 4]);
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "kanaXYcd");
    framebind_host_destroy(host);
}

#[test]
fn a_replacement_refuses_bad_values() {
    const NONE: (i64, i64) = (-1, -1);
    let (host, mut clock) = name_focused();
    assert!(commit(host, "abcd"));
    settle(host, &mut clock);
    let before = snapshot(host);
    for op in [EDIT_SET_SELECTION, EDIT_MENU, EDIT_RESET, 2, 12, -1] {
        assert!(!replace(host, op, "a", NONE, NONE), "op {op}");
    }
    for bad in [(-1, 2), (0, -1), (-2, -2), (3, 2), (i64::MIN, 0)] {
        assert!(!replace(host, EDIT_COMMIT, "a", bad, NONE), "range {bad:?}");
        assert!(
            !replace(host, EDIT_COMPOSE, "a", NONE, bad),
            "select {bad:?}"
        );
    }
    assert!(
        !replace(host, EDIT_COMPOSE, "a", NONE, (0, 2)),
        "past the text"
    );
    assert!(
        !replace(host, EDIT_COMMIT, "a", NONE, (0, 1)),
        "a commit selects nothing"
    );
    let lone = [0xD800_u16];
    // SAFETY: a live array with its length, then null with a length, which is refused unread.
    let refused = unsafe {
        [
            framebind_host_ime_replace(host, EDIT_COMMIT, lone.as_ptr(), 1, -1, -1, -1, -1),
            framebind_host_ime_replace(host, EDIT_COMMIT, null(), 1, -1, -1, -1, -1),
        ]
    };
    assert_eq!(refused, [false; 2]);
    assert_eq!(snapshot(host), before, "a refused call changes nothing");
    framebind_host_destroy(host);
}

#[test]
fn an_edit_without_a_field_wants_no_frame() {
    let (host, _clock) = fields_host();
    assert!(!commit(host, "abc"), "no field has the focus");
    assert!(!frame_due(host));
    framebind_host_destroy(host);
}

/// The heap operations of a one-character commit through the export with an array built before
/// the call: the core's own call of the edit (40) and the one string the export decodes the text
/// into. 153 before effect and memo reruns kept their lists' room (2026-12-17), and 57 while a tapped
/// field showed a caret handle, whose timer each edit started again (2026-12-25).
const COMMIT_HEAP_OPS: u64 = 41;

#[test]
fn an_edit_counts_its_heap() {
    let (host, mut clock) = name_focused();
    let units = [u16::from(b'b')];
    let commit_units = |host: i64| {
        heap::ops_here(|| {
            // SAFETY: `units` is live for the call, with its length.
            unsafe { framebind_host_ime_edit(host, EDIT_COMMIT, units.as_ptr(), 1, 1, 0) };
        })
    };
    for _ in 0..3 {
        commit_units(host);
        framebind_host_frame(host, clock.next());
        drain(host);
    }
    for round in 0..3 {
        let ops = commit_units(host);
        framebind_host_frame(host, clock.next());
        drain(host);
        assert!(ops > 0, "an edit allocates");
        assert_eq!(ops, COMMIT_HEAP_OPS, "round {round}");
    }
    // Beside the core's own call of the same edit: the export adds the decoded string.
    let edit = ImeEdit::Commit {
        text: "c".to_owned(),
        cursor: 1,
    };
    let through_core = {
        let mut held = host_of(host).expect("a live host");
        heap::ops_here(|| {
            held.core_mut().app_mut().ime_edit(edit);
        })
    };
    assert_eq!(
        through_core + 1,
        COMMIT_HEAP_OPS,
        "the export adds one string"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_selection_past_the_end_changes_nothing() {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "abc"));
    settle(host, &mut clock);
    let before = snapshot(host);
    // A field took the call, and the buffer ignores an end past its text.
    assert!(send(host, EDIT_SET_SELECTION, "", 1, 4));
    assert!(send(host, EDIT_SET_SELECTION, "", 4, 4));
    assert!(send(host, EDIT_SET_SELECTION, "", 0, i64::MAX));
    settle(host, &mut clock);
    assert_eq!(snapshot(host), before);
    framebind_host_destroy(host);
}

#[test]
fn a_selection_inside_a_pair_rounds_down() {
    // "a😀b" is 4 units; unit 2 is the second half of the emoji's pair.
    let (host, mut clock) = name_focused();
    assert!(commit(host, "a😀b"));
    settle(host, &mut clock);
    assert!(send(host, EDIT_SET_SELECTION, "", 2, 2));
    settle(host, &mut clock);
    let held = info(host).expect("focused");
    assert_eq!(held.len_utf16, 4);
    assert_eq!(held.selection_start, held.selection_end, "a caret");
    assert!(
        [1, 3].contains(&held.selection_start),
        "the caret sits on a pair's edge, not inside it: {}",
        held.selection_start
    );
    assert_eq!(field_text(host, "Name"), "a😀b", "the text is unchanged");
    framebind_host_destroy(host);
}

#[test]
fn a_long_copy_is_handed_over() {
    // A copy longer than an `EditBuffer`'s default limit (an app's `clipboard_copy`) is not
    // refused for its length.
    let (host, _clock) = name_focused();
    let units = framebind_text::DEFAULT_MAX_LEN_BYTES + 1;
    host_of(host)
        .expect("a live host")
        .hold_copy("a".repeat(units));
    let mut out = vec![0_u16; units];
    // SAFETY: `out` is live for the call, with the capacity given.
    let short = unsafe { framebind_host_request_text(host, out.as_mut_ptr(), units - 1) };
    assert_eq!(short, -1, "one unit short: the copy stays");
    // SAFETY: as above.
    let written = unsafe { framebind_host_request_text(host, out.as_mut_ptr(), units) };
    assert_eq!(written, i64::try_from(units).expect("a small number"));
    assert!(out.iter().all(|&unit| unit == u16::from(b'a')));
    framebind_host_destroy(host);
}

#[test]
fn an_empty_drain_allocates_nothing() {
    let (host, mut clock) = name_focused();
    drain(host);
    settle(host, &mut clock);
    // The shell drains after every call and every frame.
    let mut out = blank_request();
    let ops = heap::ops_here(|| {
        // SAFETY: `out` is a live, aligned `WireRequest` for the call.
        assert!(!unsafe { framebind_host_take_request(host, &mut out) });
    });
    assert_eq!(ops, 0, "a drain with nothing queued allocates nothing");
    framebind_host_destroy(host);
}

#[test]
fn an_empty_editor_read_allocates_nothing() {
    let (host, _clock) = name_focused();
    info(host);
    let ops = heap::ops_here(|| {
        info(host);
    });
    assert_eq!(ops, 0, "the shell reads it for every query");
    framebind_host_destroy(host);
}

#[test]
fn typing_leaves_no_frame_at_rest() {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "ab"));
    settle(host, &mut clock);
    assert!(
        !framebind_host_frame(host, clock.next()),
        "no frame is wanted"
    );
    let deadline = framebind_host_next_deadline_ns(host);
    assert!(
        deadline > clock.0,
        "the caret blink's next step is a time after the last frame"
    );
    framebind_host_destroy(host);

    // The focus leaves: nothing blinks and nothing is owed.
    let (host, mut clock) = password_focused();
    assert!(send(host, EDIT_ACTION, "", i64::from(RETURN_DONE), 0));
    settle(host, &mut clock);
    assert!(!framebind_host_frame(host, clock.next()));
    assert_eq!(
        framebind_host_next_deadline_ns(host),
        -1,
        "nothing blinks without a focus"
    );
    assert!(!frame_due(host));
    framebind_host_destroy(host);
}

/// A marker password of a length no other number in a log line has.
const MARKER: &str = "Zq9-marker-hunter2-xyz";

#[test]
fn typed_text_reaches_no_log_line_or_debug() {
    take_lines();
    let (host, mut clock) = password_focused();
    assert!(commit(host, MARKER));
    assert!(send(host, EDIT_COMPOSE, MARKER, 1, 0));
    assert!(send(host, EDIT_FINISH_COMPOSING, "", 0, 0));
    assert_eq!(
        framebind_host_key(host, KEY_BACKSPACE, 0, 0, false, true),
        TAKEN
    );
    settle(host, &mut clock);
    click(host, &mut clock, "Show password");
    let length = MARKER.len().to_string();
    for (_, line) in take_lines() {
        assert!(
            !line.contains("Zq9") && !line.contains("hunter2"),
            "a log line: {line}"
        );
        assert!(
            !line
                .split(|c: char| !c.is_ascii_digit())
                .any(|token| token == length),
            "a log line holds the typed length: {line}"
        );
    }
    // The requests the app queued for the field, as the core prints them.
    let mut held = host_of(host).expect("a live host");
    while let Some((request, _)) = held.core_mut().next_request() {
        let shown = format!("{request:?}");
        assert!(
            !shown.contains("Zq9") && !shown.contains("hunter2"),
            "{shown}"
        );
    }
    drop(held);
    framebind_host_destroy(host);
}

#[test]
fn a_typed_secret_keeps_its_traits() {
    let (host, mut clock) = password_focused();
    let secret = EDITOR_SECURE | EDITOR_NO_SUGGESTIONS | EDITOR_NO_WRITING_TOOLS;
    assert!(commit(host, MARKER));
    settle(host, &mut clock);
    let held = info(host).expect("the password has the focus");
    assert_eq!(held.flags, secret);
    assert_eq!(held.keyboard, KEYBOARD_ASCII);
    framebind_host_destroy(host);
}
