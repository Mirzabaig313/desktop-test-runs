//! The clipboard through the exports, on the gallery's Fields page: a copy hands its text out
//! once, a cut deletes only once its copy is confirmed, a paste reaches the field, and a
//! sensitive copy is refused with its clear on every target but the iPhone, the ones these tests
//! run on among them.

use std::ptr::null;

use framebind_host::utf16::MAX_TEXT_UNITS;

use super::input::{commit, of_kind, send, take_all, take_all_keeping_copy};
use super::*;
use crate::codes::{
    DEVICE_IPHONE, DEVICE_OTHER, EDIT_ACTION, EDIT_MENU, MENU_COPY, MENU_CUT, MENU_PASTE,
    MENU_SELECT_ALL, REQUEST_CLEAR_CLIPBOARD, REQUEST_COPY, REQUEST_PASTE, RETURN_DONE,
    RETURN_NEXT,
};
use crate::ime::{WireRequest, wipes};

// The refusal tests below are built where sensitive copies are refused: every target but the
// iPhone device, where the copy and its clear reach the shell.
#[cfg(not(all(target_os = "ios", target_env = "", target_abi = "")))]
const _: () = assert!(!crate::ime::ON_IPHONE);

/// One second on the frame clock.
const SECOND_NS: i64 = 1_000_000_000;

/// The heap operations of a one-unit paste into a focused field, measured on the first run: the
/// core's own call of the same paste (`HostCore::paste`: the decoded string and the field's
/// edit), to which the export adds none. 153 before effect and memo reruns kept their lists'
/// room (2026-12-17), and 57 while a tapped field showed a caret handle, whose timer each edit started
/// again (2026-12-25).
const PASTE_HEAP_OPS: u64 = 41;

/// One paste through the export, a null pointer for no text.
fn paste(host: i64, units: &[u16]) -> bool {
    let pointer = if units.is_empty() {
        null()
    } else {
        units.as_ptr()
    };
    // SAFETY: the pointer is null with length 0, or the start of `units`, live for the call.
    unsafe { framebind_host_paste(host, pointer, units.len()) }
}

/// The Name field focused, holding `text`, all of it selected, with every request taken.
fn name_selected(text: &str) -> (i64, Clock) {
    let (host, mut clock) = name_focused();
    assert!(commit(host, text));
    assert!(send(host, EDIT_MENU, "", i64::from(MENU_SELECT_ALL), 0));
    settle(host, &mut clock);
    take_all(host);
    (host, clock)
}

/// The menu's `action`, then the copy request it queued, taken and held for its text.
fn copy_of(host: i64, clock: &mut Clock, action: i32) -> Option<WireRequest> {
    send(host, EDIT_MENU, "", i64::from(action), 0);
    settle(host, clock);
    of_kind(&take_all_keeping_copy(host), REQUEST_COPY)
        .first()
        .copied()
}

/// The held copy's text through the export, into a buffer of `units`.
fn copied_text(host: i64, units: usize) -> Option<String> {
    let mut out = vec![0_u16; units.max(1)];
    // SAFETY: `out` is live for the call, with the capacity given.
    let written = unsafe { framebind_host_request_text(host, out.as_mut_ptr(), out.len()) };
    let written = usize::try_from(written).ok()?;
    String::from_utf16(&out[..written]).ok()
}

/// The revealed password holding `hunter2`, all of it selected, with every request taken.
fn password_selected() -> (i64, Clock) {
    let (host, mut clock) = super::secrets::password_with("hunter2", true);
    assert!(send(host, EDIT_MENU, "", i64::from(MENU_SELECT_ALL), 0));
    settle(host, &mut clock);
    take_all(host);
    (host, clock)
}

#[test]
fn a_copy_hands_out_its_text() {
    let (host, mut clock) = name_selected("abc");
    let copy = copy_of(host, &mut clock, MENU_COPY).expect("a copy request");
    assert_eq!(copy.numbers[0], 0, "not sensitive");
    assert_eq!(copy.text_units, 3);
    let before = wipes();
    assert_eq!(copied_text(host, copy.text_units).as_deref(), Some("abc"));
    assert_eq!(wipes() - before, 1, "Rust's copy is wiped once handed out");
    assert_eq!(copied_text(host, 8), None, "the text is handed out once");
    assert!(
        !framebind_host_copied(host, copy.numbers[1]),
        "a copy that is no cut changes no field"
    );
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "abc");
    framebind_host_destroy(host);
}

#[test]
fn a_cut_deletes_only_after_copied() {
    let (host, mut clock) = name_selected("abc");
    let cut = copy_of(host, &mut clock, MENU_CUT).expect("a cut queues a copy");
    assert_eq!(cut.numbers[0], 0, "a cut is never sensitive");
    assert_eq!(copied_text(host, cut.text_units).as_deref(), Some("abc"));
    settle(host, &mut clock);
    assert_eq!(
        field_text(host, "Name"),
        "abc",
        "kept until the copy is confirmed"
    );
    assert!(
        !framebind_host_copied(host, cut.numbers[1] + 1),
        "another serial confirms nothing"
    );
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "abc");
    assert!(
        framebind_host_copied(host, cut.numbers[1]),
        "the cut's own serial"
    );
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "", "the cut text went");
    assert!(
        !framebind_host_copied(host, cut.numbers[1]),
        "a cut is confirmed once"
    );
    framebind_host_destroy(host);
}

#[test]
fn a_paste_reaches_the_field() {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "ab"));
    settle(host, &mut clock);
    take_all(host);
    send(host, EDIT_MENU, "", i64::from(MENU_PASTE), 0);
    settle(host, &mut clock);
    let pastes = of_kind(&take_all(host), REQUEST_PASTE);
    assert_eq!(pastes.len(), 1, "the field asks for the clipboard's text");
    assert_eq!((pastes[0].numbers, pastes[0].text_units), ([0; 4], 0));
    let units: Vec<u16> = "xy😀".encode_utf16().collect();
    assert!(paste(host, &units));
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "abxy😀");
    assert!(
        paste(host, &[]),
        "an empty paste is taken and changes nothing"
    );
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "abxy😀");
    framebind_host_destroy(host);
}

#[test]
fn paste_refuses_bad_text() {
    let (host, mut clock) = name_focused();
    assert!(commit(host, "ab"));
    settle(host, &mut clock);
    take_all(host);
    assert!(!paste(host, &[0xD800]), "a lone surrogate");
    assert!(!paste(host, &[u16::from(b'a'), 0xDC00]), "a lone low half");
    let over = vec![u16::from(b'a'); MAX_TEXT_UNITS + 1];
    assert!(!paste(host, &over), "over the cap");
    // SAFETY: a null pointer with a length is the case under test; nothing is read.
    assert!(!unsafe { framebind_host_paste(host, null(), 3) });
    let bytes = [0_u8; 8];
    // SAFETY: the pointer stays inside `bytes`; it is odd, so it is misaligned for `u16`.
    let odd = unsafe { bytes.as_ptr().add(1) }.cast::<u16>();
    // SAFETY: a misaligned pointer is the case under test; nothing is read.
    assert!(!unsafe { framebind_host_paste(host, odd, 2) });
    assert!(!frame_due(host), "a refused paste wants no frame");
    assert!(take_all(host).is_empty(), "and queues nothing");
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "ab");
    assert!(!paste(0, &[u16::from(b'a')]), "handle 0");
    framebind_host_destroy(host);
    assert!(!paste(host, &[u16::from(b'a')]), "a destroyed handle");
}

#[test]
fn copied_refuses_a_negative_serial() {
    let (host, mut clock) = name_selected("abc");
    let cut = copy_of(host, &mut clock, MENU_CUT).expect("a cut queues a copy");
    assert_eq!(copied_text(host, cut.text_units).as_deref(), Some("abc"));
    for serial in [-1, i64::MIN] {
        assert!(!framebind_host_copied(host, serial), "serial {serial}");
    }
    assert!(!framebind_host_copied(0, cut.numbers[1]), "handle 0");
    assert!(!frame_due(host), "a refused call wants no frame");
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "abc", "nothing was cut");
    assert!(
        framebind_host_copied(host, cut.numbers[1]),
        "the cut still waits for its own serial"
    );
    framebind_host_destroy(host);
    assert!(
        !framebind_host_copied(host, cut.numbers[1]),
        "a destroyed handle"
    );
}

#[cfg(not(all(target_os = "ios", target_env = "", target_abi = "")))]
#[test]
fn a_sensitive_copy_is_refused() {
    let (host, mut clock) = password_selected();
    send(host, EDIT_MENU, "", i64::from(MENU_COPY), 0);
    settle(host, &mut clock);
    let before = wipes();
    let copies = of_kind(&take_all_keeping_copy(host), REQUEST_COPY);
    assert!(copies.is_empty(), "no sensitive copy reaches the drain");
    assert_eq!(wipes() - before, 1, "the refused copy's text is wiped");
    assert_eq!(copied_text(host, 64), None, "no copy is held");
    framebind_host_destroy(host);
}

#[cfg(not(all(target_os = "ios", target_env = "", target_abi = "")))]
#[test]
fn a_refused_copys_clear_never_comes() {
    let (host, mut clock) = password_selected();
    send(host, EDIT_MENU, "", i64::from(MENU_COPY), 0);
    settle(host, &mut clock);
    take_all(host);
    // The core queues the clear 60 s after the copy: 70 s of frames, one a second.
    let mut clears = 0;
    for _ in 0..70 {
        clock.0 += SECOND_NS;
        framebind_host_frame(host, clock.0);
        clears += of_kind(&take_all(host), REQUEST_CLEAR_CLIPBOARD).len();
    }
    assert_eq!(clears, 0, "a refused copy's clear is dropped too");
    framebind_host_destroy(host);
}

#[test]
fn a_paste_counts_its_heap() {
    let (host, mut clock) = name_focused();
    let units = [u16::from(b'b')];
    let paste_units = |host: i64| {
        heap::ops_here(|| {
            paste(host, &units);
        })
    };
    for _ in 0..3 {
        paste_units(host);
        framebind_host_frame(host, clock.next());
        take_all(host);
    }
    for round in 0..3 {
        let ops = paste_units(host);
        framebind_host_frame(host, clock.next());
        take_all(host);
        assert!(ops > 0, "a paste allocates");
        assert_eq!(ops, PASTE_HEAP_OPS, "round {round}");
    }
    // Beside the core's own call of the same paste: the export adds nothing.
    let through_core = {
        let mut held = host_of(host).expect("a live host");
        heap::ops_here(|| {
            held.core_mut().paste(&units);
        })
    };
    assert_eq!(through_core, PASTE_HEAP_OPS, "the export adds nothing");
    framebind_host_destroy(host);
}

#[test]
fn clipboard_calls_want_no_frame_at_rest() {
    let (host, mut clock) = name_selected("abc");
    let cut = copy_of(host, &mut clock, MENU_CUT).expect("a cut queues a copy");
    assert_eq!(copied_text(host, cut.text_units).as_deref(), Some("abc"));
    assert!(framebind_host_copied(host, cut.numbers[1]));
    settle(host, &mut clock);
    send(host, EDIT_MENU, "", i64::from(MENU_PASTE), 0);
    settle(host, &mut clock);
    take_all(host);
    assert!(paste(host, &[u16::from(b'q')]));
    settle(host, &mut clock);
    assert!(
        !framebind_host_frame(host, clock.next()),
        "no frame is wanted"
    );
    assert!(!frame_due(host));
    assert!(
        framebind_host_next_deadline_ns(host) > clock.0,
        "only the caret's blink is due"
    );
    // The focus leaves through the Email and Password fields: nothing is owed.
    for action in [RETURN_NEXT, RETURN_NEXT, RETURN_DONE] {
        assert!(send(host, EDIT_ACTION, "", i64::from(action), 0));
        settle(host, &mut clock);
    }
    take_all(host);
    assert!(!framebind_host_frame(host, clock.next()));
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "nothing waits");
    framebind_host_destroy(host);
}

/// `host` hands sensitive copies over as an iPhone device does, through the test seam.
fn as_iphone(host: i64) {
    host_of(host).expect("a live host").pretend_iphone(true);
}

#[test]
fn an_iphone_hands_a_sensitive_copy_over() {
    let (host, mut clock) = password_selected();
    as_iphone(host);
    let copy = copy_of(host, &mut clock, MENU_COPY).expect("the copy reaches the drain");
    assert_eq!(copy.numbers[0], 1, "sensitive");
    assert_eq!(copy.text_units, 7);
    let before = wipes();
    assert_eq!(
        copied_text(host, copy.text_units).as_deref(),
        Some("hunter2")
    );
    assert_eq!(wipes() - before, 1, "Rust's copy is wiped once handed over");
    assert_eq!(copied_text(host, 8), None, "handed over once");
    framebind_host_destroy(host);
}

#[test]
fn an_iphones_sensitive_copy_is_cleared_once() {
    let (host, mut clock) = password_selected();
    as_iphone(host);
    let copy = copy_of(host, &mut clock, MENU_COPY).expect("the copy reaches the drain");
    assert!(copied_text(host, copy.text_units).is_some());
    let mut clears = Vec::new();
    for _ in 0..70 {
        clock.0 += SECOND_NS;
        framebind_host_frame(host, clock.0);
        clears.extend(of_kind(&take_all(host), REQUEST_CLEAR_CLIPBOARD));
    }
    assert_eq!(clears.len(), 1, "one clear, 60 s after the copy");
    assert_eq!(clears[0].numbers[1], copy.numbers[1], "the copy's serial");
    framebind_host_destroy(host);
}

#[test]
fn set_device_refuses_bad_codes_and_repeats() {
    let (host, _clock) = name_focused();
    for code in [-1, 2, i32::MIN, i32::MAX] {
        assert!(!framebind_host_set_device(host, code), "code {code}");
    }
    assert!(
        framebind_host_set_device(host, DEVICE_OTHER),
        "the first known code"
    );
    assert!(!framebind_host_set_device(host, DEVICE_IPHONE), "told once");
    assert!(!framebind_host_set_device(0, DEVICE_OTHER), "handle 0");
    framebind_host_destroy(host);
    assert!(
        !framebind_host_set_device(host, DEVICE_OTHER),
        "a destroyed handle"
    );
}

#[cfg(not(all(target_os = "ios", target_env = "", target_abi = "")))]
#[test]
fn a_told_iphone_refuses_off_the_device_target() {
    let (host, mut clock) = password_selected();
    assert!(framebind_host_set_device(host, DEVICE_IPHONE));
    send(host, EDIT_MENU, "", i64::from(MENU_COPY), 0);
    settle(host, &mut clock);
    let copies = of_kind(&take_all_keeping_copy(host), REQUEST_COPY);
    assert!(
        copies.is_empty(),
        "the target, not the shell, is the first gate"
    );
    framebind_host_destroy(host);
}

#[test]
fn copied_refuses_an_older_cuts_serial() {
    let (host, mut clock) = name_selected("abc");
    let first = copy_of(host, &mut clock, MENU_CUT).expect("a cut queues a copy");
    assert!(copied_text(host, first.text_units).is_some());
    let second = copy_of(host, &mut clock, MENU_CUT).expect("a second cut");
    assert!(copied_text(host, second.text_units).is_some());
    assert_ne!(first.numbers[1], second.numbers[1]);
    assert!(
        !framebind_host_copied(host, first.numbers[1]),
        "the older cut's serial"
    );
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "abc", "nothing was cut");
    assert!(framebind_host_copied(host, second.numbers[1]));
    settle(host, &mut clock);
    assert_eq!(field_text(host, "Name"), "");
    framebind_host_destroy(host);
}

#[test]
fn paste_without_a_focused_field_is_refused() {
    let (host, _clock) = fields_host();
    assert!(!paste(host, &[u16::from(b'a')]));
    assert!(!frame_due(host), "and wants no frame");
    framebind_host_destroy(host);
}

#[test]
fn a_paste_request_is_taken_in_the_call() {
    // The shell's drain runs right after the menu call, with no frame between.
    let (host, mut clock) = name_focused();
    settle(host, &mut clock);
    take_all(host);
    send(host, EDIT_MENU, "", i64::from(MENU_PASTE), 0);
    let pastes = of_kind(&take_all(host), REQUEST_PASTE);
    assert_eq!(pastes.len(), 1, "the paste request is there at once");
    framebind_host_destroy(host);
}
