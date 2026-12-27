//! The text input's protocol state, its checks of each event and its counts at the boundary, as
//! plain values.

use framebind_core::image::Zeroizing;
use framebind_core::{Capitalize, EnterAction, InputConfig, InputKind};

use super::offsets::{MAX_SURROUNDING_BYTES, surrounding, units_after, units_before};
use super::*;
use crate::wayland::seat::WindowFocus;
use crate::wayland::window::WindowId;

const TEXT: ContentType = ContentType {
    hint: 0,
    purpose: purpose::NORMAL,
};

fn config(kind: InputKind) -> InputConfig {
    InputConfig::new(kind, EnterAction::Done, true, Capitalize::Sentences)
}

fn raw(bytes: &[u8]) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(bytes.to_vec())
}

fn commit(text: &str) -> TextInputSignal {
    TextInputSignal::Commit {
        text: raw(text.as_bytes()),
    }
}

fn preedit(text: &str, cursor_begin: i32, cursor_end: i32) -> TextInputSignal {
    TextInputSignal::Preedit {
        text: raw(text.as_bytes()),
        cursor_begin,
        cursor_end,
    }
}

/// A state entered on the window with a plain field enabled, its first commit sent.
fn enabled() -> TextInputState {
    let mut state = TextInputState::default();
    state.start(Some(TEXT), FieldView::default);
    state.enter(FieldView::default);
    assert!(state.take_outgoing().is_some(), "the enable is sent");
    state
}

fn done(state: &mut TextInputState, serial: u32) -> Option<DoneEdit> {
    state.event(TextInputSignal::Done { serial }, false)
}

#[test]
fn offsets_convert_across_a_surrogate_pair() {
    // "a", U+1F600 (4 bytes, 2 units), "b".
    let text = "a\u{1F600}b";
    assert_eq!(units_after(text, 1), Some(1));
    assert_eq!(units_after(text, 5), Some(3), "the pair counts two units");
    assert_eq!(units_after(text, 6), Some(4));
    assert_eq!(units_after(text, 3), None, "inside the pair");
    assert_eq!(units_after(text, 7), None, "past the end");
    assert_eq!(units_before(text, 5), Some(3));
    assert_eq!(units_before(text, 2), None, "inside the pair");
    assert_eq!(units_before(text, 7), None, "past the start");
}

#[test]
fn delete_lengths_count_in_utf8_bytes() {
    // "é" (2 bytes, 1 unit), U+1F600 (4 bytes, 2 units).
    let before = "\u{e9}\u{1F600}";
    assert_eq!(units_before(before, 4), Some(2));
    assert_eq!(units_before(before, 6), Some(3));
    assert_eq!(units_before(before, 3), None);
    assert_eq!(units_after(before, 2), Some(1));
}

#[test]
fn badly_formed_utf8_is_refused() {
    assert!(checked_text(raw(b"a\xffb")).is_none(), "not UTF-8");
    assert!(checked_text(raw(b"\xc3")).is_none(), "a cut sequence");
    // What `wayland-client` hands over for those bytes.
    let lossy = String::from_utf8_lossy(b"a\xffb").into_owned();
    assert!(checked_text(raw(lossy.as_bytes())).is_none(), "U+FFFD");
    let taken = checked_text(raw("a\u{e9}\u{1F600}".as_bytes()));
    assert_eq!(
        taken.as_deref().map(String::as_str),
        Some("a\u{e9}\u{1F600}")
    );
}

#[test]
fn a_bad_event_drops_its_whole_done() {
    let mut state = enabled();
    state.event(preedit("ok", -1, -1), false);
    state.event(TextInputSignal::Commit { text: raw(b"\xff") }, false);
    assert!(done(&mut state, 1).is_none());
    assert!(!state.shows_preedit());
    assert!(state.take_restart(), "the input method starts again");
    // The next `done` starts afresh.
    state.event(commit("x"), false);
    assert!(done(&mut state, 1).is_some_and(|edit| edit.commit.is_some()));
}

#[test]
fn an_oversized_commit_is_refused() {
    let at_bound = "a".repeat(MAX_IME_TEXT_BYTES);
    assert!(checked_text(raw(at_bound.as_bytes())).is_some());
    let over = "a".repeat(MAX_IME_TEXT_BYTES + 1);
    assert!(checked_text(raw(over.as_bytes())).is_none());
    let mut state = enabled();
    state.event(commit(&over), false);
    assert!(done(&mut state, 1).is_none());
}

#[test]
fn an_oversized_preedit_is_refused() {
    let mut state = enabled();
    state.event(preedit(&"a".repeat(MAX_IME_TEXT_BYTES + 1), -1, -1), false);
    assert!(done(&mut state, 1).is_none());
}

#[test]
fn a_preedit_cursor_is_counted_in_units() {
    let mut state = enabled();
    // The cursor after "か" (3 bytes, 1 unit), a selection over U+1F600 (4 bytes, 2 units).
    state.event(preedit("か\u{1F600}な", 3, 7), false);
    let edit = done(&mut state, 1).expect("taken");
    let shown = edit.preedit.expect("a preedit");
    assert_eq!(shown.text.as_str(), "か\u{1F600}な");
    assert_eq!(shown.cursor, Some((1, 3)));
    assert!(!state.shows_preedit(), "shown once the edits apply");
}

#[test]
fn a_preedit_cursor_in_reverse_order_is_taken() {
    let mut state = enabled();
    state.event(preedit("abc", 2, 1), false);
    let edit = done(&mut state, 1).expect("taken");
    assert_eq!(edit.preedit.expect("a preedit").cursor, Some((1, 2)));
}

#[test]
fn a_hidden_or_final_cursor_is_at_the_end() {
    let mut state = enabled();
    state.event(preedit("abc", -1, -1), false);
    assert_eq!(done(&mut state, 1).and_then(|e| e.preedit?.cursor), None);
    state.event(preedit("abc", 3, 3), false);
    assert_eq!(done(&mut state, 1).and_then(|e| e.preedit?.cursor), None);
}

#[test]
fn a_bad_preedit_cursor_is_refused() {
    for (begin, end) in [(1, 9), (-1, 2), (2, -1), (-2, -2), (0, 4), (4, 4)] {
        let mut state = enabled();
        // "か" is three bytes: 1 and 2 are inside it, 4 is past the end.
        state.event(preedit("か", begin, end), false);
        assert!(done(&mut state, 1).is_none(), "{begin}, {end}");
    }
    let mut state = enabled();
    state.event(preedit("か", 1, 1), false);
    assert!(done(&mut state, 1).is_none(), "inside a code point");
}

#[test]
fn a_newer_event_replaces_the_older() {
    let mut state = enabled();
    state.event(commit("first"), false);
    state.event(commit("second"), false);
    state.event(
        TextInputSignal::Delete {
            before: 1,
            after: 0,
        },
        false,
    );
    state.event(
        TextInputSignal::Delete {
            before: 2,
            after: 3,
        },
        false,
    );
    let edit = done(&mut state, 1).expect("taken");
    assert_eq!(edit.commit.as_deref().map(String::as_str), Some("second"));
    assert_eq!(edit.delete, Some((2, 3)));
}

#[test]
fn a_done_while_disabled_changes_nothing() {
    let mut state = TextInputState::default();
    state.enter(FieldView::default);
    state.event(commit("x"), false);
    assert!(done(&mut state, 0).is_none(), "no field");
    let mut state = enabled();
    state.start(None, FieldView::default);
    state.event(commit("x"), false);
    assert!(done(&mut state, 1).is_none(), "disabled");
}

#[test]
fn a_done_for_a_secret_field_changes_nothing() {
    let mut state = enabled();
    state.event(commit("x"), false);
    assert!(
        state
            .event(TextInputSignal::Done { serial: 1 }, true)
            .is_none()
    );
}

#[test]
fn a_secret_field_disables_text_input() {
    let secret = config(InputKind::Secret { revealed: false });
    assert_eq!(content_type(&secret), None);
    let revealed = config(InputKind::Secret { revealed: true });
    assert_eq!(content_type(&revealed), None);
    let mut state = enabled();
    let mut asked = false;
    state.start(content_type(&secret), || {
        asked = true;
        FieldView::default()
    });
    assert!(!asked, "nothing of a secret is read");
    let out = state.take_outgoing().expect("a disable");
    assert_eq!(out.enable, Some(false));
    assert!(out.content.is_none() && out.surrounding.is_none() && out.rectangle.is_none());
    assert!(!state.is_enabled());
}

#[test]
fn a_secret_field_sends_no_surrounding_text() {
    let mut state = enabled();
    state.start(None, FieldView::default);
    state.take_outgoing();
    state.selection_changed(|| unreachable!("a secret's text is never read"));
    assert!(state.take_outgoing().is_none());
    // A focus that comes back to the window enables nothing for it: an earlier `enable` stays
    // in force until a `disable`, so one is sent, and nothing else.
    state.leave();
    state.enter(|| unreachable!("a secret's text is never read"));
    let out = state.take_outgoing().expect("a disable");
    assert_eq!(out.enable, Some(false));
    assert!(out.content.is_none() && out.surrounding.is_none() && out.rectangle.is_none());
}

#[test]
fn the_content_type_follows_the_field() {
    let text = content_type(&config(InputKind::Text)).expect("a content type");
    assert_eq!(text.purpose, purpose::NORMAL);
    assert_eq!(
        text.hint,
        hint::COMPLETION | hint::SPELLCHECK | hint::AUTO_CAPITALIZATION
    );
    let multiline = content_type(&config(InputKind::Multiline)).expect("a content type");
    assert_ne!(multiline.hint & hint::MULTILINE, 0);
    let email = content_type(&config(InputKind::Email)).expect("a content type");
    assert_eq!(email.purpose, purpose::EMAIL);
    assert_eq!(email.hint & hint::AUTO_CAPITALIZATION, 0);
    let url = content_type(&config(InputKind::Url).with_suggestions(false));
    assert_eq!(url.map(|c| (c.purpose, c.hint)), Some((purpose::URL, 0)));
    let number = content_type(&config(InputKind::Number)).expect("a content type");
    assert_eq!(number.purpose, purpose::NUMBER);
    let words = config(InputKind::Text).with_capitalize(Capitalize::Words);
    assert_ne!(
        content_type(&words).expect("a content type").hint & hint::TITLECASE,
        0
    );
    let no_copy = config(InputKind::Text).with_copy_allowed(false);
    let no_copy = content_type(&no_copy).expect("a content type");
    assert_eq!(no_copy.hint & (hint::COMPLETION | hint::SPELLCHECK), 0);
    assert_ne!(
        no_copy.hint & hint::SENSITIVE_DATA,
        0,
        "its text stays in it"
    );
    assert_eq!(text.hint & hint::SENSITIVE_DATA, 0);
}

#[test]
fn a_secret_box_converts_with_no_width() {
    assert_eq!(
        cursor_rectangle([0.0, 30.0, 0.0, 40.0], 1.0),
        Some([0, 30, 0, 40])
    );
    assert_eq!(
        cursor_rectangle([0.0, 30.0, 0.0, 40.0], 2.0),
        Some([0, 15, 0, 20])
    );
}

#[test]
fn a_cursor_rectangle_rounds_outwards() {
    assert_eq!(
        cursor_rectangle([10.5, 20.5, 1.2, 15.1], 1.0),
        Some([10, 20, 2, 16])
    );
    assert_eq!(cursor_rectangle([f32::NAN, 0.0, 1.0, 1.0], 1.0), None);
    assert_eq!(cursor_rectangle([0.0, 0.0, 1.0, 1.0], 0.0), None);
    assert_eq!(cursor_rectangle([3.0e9, 0.0, 1.0, 1.0], 1.0), None);
}

#[test]
fn a_mismatched_serial_sends_no_state() {
    let mut state = enabled();
    state.event(commit("x"), false);
    assert!(done(&mut state, 7).is_some(), "the edits still apply");
    state.selection_changed(|| unreachable!("no state is sent"));
    assert!(state.take_outgoing().is_none());
    // The app's own next change is sent.
    state.selection_changed(FieldView::default);
    assert!(state.take_outgoing().is_some_and(|out| out.cause_other));
}

#[test]
fn a_matching_serial_sends_the_new_state() {
    let mut state = enabled();
    state.event(commit("x"), false);
    assert!(done(&mut state, 1).is_some());
    state.selection_changed(FieldView::default);
    let out = state.take_outgoing().expect("the state");
    assert!(!out.cause_other, "the input method made the change");
    assert!(out.commit && out.enable.is_none());
}

#[test]
fn each_send_counts_one_commit() {
    let mut state = enabled();
    state.selection_changed(FieldView::default);
    state.selection_changed(FieldView::default);
    assert!(state.take_outgoing().is_some());
    state.event(commit("x"), false);
    done(&mut state, 2);
    state.selection_changed(FieldView::default);
    assert!(
        state.take_outgoing().is_some_and(|out| !out.cause_other),
        "two sends, two commits: serial 2 is current"
    );
}

#[test]
fn a_leave_drops_the_pending_and_the_preedit() {
    let mut state = enabled();
    state.event(preedit("ka", -1, -1), false);
    done(&mut state, 1);
    state.preedit_applied(true);
    state.event(commit("x"), false);
    assert!(state.leave(), "the shown preedit goes");
    assert!(!state.shows_preedit());
    state.event(TextInputSignal::Done { serial: 1 }, false);
    state.selection_changed(|| unreachable!("left: nothing is sent"));
    assert!(state.take_outgoing().is_none());
    assert!(!state.leave(), "nothing shown the second time");
}

#[test]
fn an_enter_enables_the_focused_field_again() {
    let mut state = enabled();
    state.leave();
    state.enter(FieldView::default);
    let out = state.take_outgoing().expect("the enable");
    assert_eq!(out.enable, Some(true));
    assert_eq!(out.content, Some(TEXT));
}

#[test]
fn nothing_is_sent_before_an_enter() {
    let mut state = TextInputState::default();
    state.start(Some(TEXT), || unreachable!("not entered"));
    state.selection_changed(|| unreachable!("not entered"));
    assert!(state.take_outgoing().is_none());
}

#[test]
fn a_disable_replaces_a_state_not_yet_sent() {
    let mut state = enabled();
    state.selection_changed(|| FieldView {
        surrounding: Some(surrounding("ab", "", "")),
        rectangle: Some([0, 0, 1, 1]),
    });
    state.start(None, FieldView::default);
    let out = state.take_outgoing().expect("the disable");
    assert_eq!(out.enable, Some(false));
    assert!(out.surrounding.is_none() && out.rectangle.is_none());
}

#[test]
fn the_surrounding_text_keeps_the_cursor() {
    let sent = surrounding("before ", "sel", " after");
    assert_eq!(sent.text.as_str(), "before sel after");
    assert_eq!((sent.anchor, sent.cursor), (7, 10));
    let composing = surrounding("ab", "", "cd");
    assert_eq!(composing.text.as_str(), "abcd");
    assert_eq!((composing.anchor, composing.cursor), (2, 2));
}

#[test]
fn the_surrounding_text_stays_within_the_bound() {
    let before = "\u{e9}".repeat(MAX_SURROUNDING_BYTES);
    let after = "x".repeat(MAX_SURROUNDING_BYTES);
    let sent = surrounding(&before, "", &after);
    assert!(sent.text.len() <= MAX_SURROUNDING_BYTES);
    assert_eq!(
        sent.text.len(),
        MAX_SURROUNDING_BYTES,
        "the bound is filled"
    );
    let cursor = usize::try_from(sent.cursor).expect("an offset");
    assert!(sent.text.is_char_boundary(cursor));
    assert!(sent.text[..cursor].chars().all(|c| c == '\u{e9}'));
    assert!(sent.text[cursor..].chars().all(|c| c == 'x'));
    // One side short: the other takes what is left.
    let sent = surrounding("ab", "", &after);
    assert_eq!(sent.text.len(), MAX_SURROUNDING_BYTES);
    assert_eq!(sent.cursor, 2);
}

#[test]
fn a_long_selection_keeps_the_cursor_end() {
    let selected = "\u{1F600}".repeat(MAX_SURROUNDING_BYTES);
    let sent = surrounding("before", &selected, "after");
    assert_eq!(sent.anchor, 0, "nothing before a cut selection");
    let cursor = usize::try_from(sent.cursor).expect("an offset");
    assert_eq!(&sent.text[cursor..], "", "the bound is the selection's");
    assert_eq!(cursor, MAX_SURROUNDING_BYTES, "whole code points");
}

#[test]
fn the_surrounding_text_stops_at_a_nul() {
    let sent = surrounding("a\0bc", "de", "f\0g");
    assert_eq!(sent.text.as_str(), "bcdef");
    assert_eq!((sent.anchor, sent.cursor), (2, 4));
    let sent = surrounding("ab", "c\0d", "e");
    assert_eq!(sent.text.as_str(), "de");
    assert_eq!((sent.anchor, sent.cursor), (0, 1));
    assert!(!sent.text.contains('\0'));
}

#[test]
fn a_new_object_counts_commits_from_zero() {
    let mut state = enabled();
    state.selection_changed(FieldView::default);
    state.take_outgoing();
    assert!(!state.released(), "no preedit shown");
    state.enter(FieldView::default);
    assert!(
        state.take_outgoing().is_some(),
        "the new object's first commit"
    );
    state.event(commit("x"), false);
    done(&mut state, 1);
    state.selection_changed(FieldView::default);
    assert!(state.take_outgoing().is_some(), "serial 1 is current");
}

#[test]
fn an_enable_asks_for_a_reset_once() {
    let mut state = TextInputState::default();
    state.enter(FieldView::default);
    assert!(!state.take_reset(), "no field");
    state.start(Some(TEXT), FieldView::default);
    assert!(state.take_reset());
    assert!(!state.take_reset(), "once");
    state.selection_changed(FieldView::default);
    assert!(!state.take_reset(), "no new connection");
}

#[test]
fn a_measured_caret_is_sent_when_it_moved() {
    let mut state = TextInputState::default();
    state.start(Some(TEXT), FieldView::default);
    state.enter(|| FieldView {
        surrounding: None,
        rectangle: Some([0, 0, 1, 20]),
    });
    state.take_outgoing();
    state.rectangle_measured(Some([0, 0, 1, 20]));
    assert!(state.take_outgoing().is_none(), "the same place");
    state.rectangle_measured(None);
    assert!(state.take_outgoing().is_none(), "nothing measured");
    state.rectangle_measured(Some([40, 0, 1, 20]));
    let out = state.take_outgoing().expect("moved");
    assert_eq!(out.rectangle, Some([40, 0, 1, 20]));
    assert!(out.surrounding.is_none() && out.enable.is_none());
    state.start(None, FieldView::default);
    state.take_outgoing();
    state.rectangle_measured(Some([80, 0, 1, 20]));
    assert!(state.take_outgoing().is_none(), "disabled");
}

#[test]
fn events_go_to_the_entered_window() {
    let mut focus = WindowFocus::default();
    let first = Some(WindowId::FIRST);
    assert_eq!(
        route(&mut focus, None, false),
        (None, None),
        "before an enter"
    );
    assert_eq!(route(&mut focus, Some(first), false), (None, first));
    assert_eq!(route(&mut focus, None, false), (None, first));
    // An enter on a surface the host did not make leaves the window and goes nowhere.
    assert_eq!(route(&mut focus, Some(None), false), (first, None));
    assert_eq!(route(&mut focus, None, false), (None, None));
    route(&mut focus, Some(first), false);
    assert_eq!(route(&mut focus, None, true), (None, first), "the leave");
    assert_eq!(route(&mut focus, None, false), (None, None), "after it");
}

#[test]
fn an_owed_state_goes_with_the_next_matching_done() {
    let mut state = enabled();
    state.event(commit("x"), false);
    assert!(done(&mut state, 7).is_some());
    state.selection_changed(|| unreachable!("owed, not sent"));
    state.done_applied(|| unreachable!("this `done` was not ours"));
    state.rectangle_measured(Some([9, 0, 1, 20]));
    assert!(state.take_outgoing().is_none(), "nothing while owed");
    // A `done` with our count and no edits of its own sends what is owed.
    assert!(done(&mut state, 1).is_some());
    state.done_applied(|| FieldView {
        surrounding: Some(surrounding("x", "", "")),
        rectangle: Some([9, 0, 1, 20]),
    });
    let out = state.take_outgoing().expect("the owed state");
    assert!(out.surrounding.is_some() && out.rectangle.is_some() && !out.cause_other);
    state.done_applied(|| unreachable!("sent once"));
    assert!(state.take_outgoing().is_none());
}

#[test]
fn an_enter_without_a_field_disables() {
    let mut state = TextInputState::default();
    state.enter(|| unreachable!("no field to read"));
    let out = state.take_outgoing().expect("a disable");
    assert_eq!(out.enable, Some(false));
    assert!(out.content.is_none() && out.surrounding.is_none() && out.rectangle.is_none());
}

#[test]
fn the_requests_go_in_the_protocols_order() {
    let out = Outgoing {
        enable: Some(true),
        content: Some(TEXT),
        surrounding: Some(surrounding("a", "", "")),
        cause_other: true,
        rectangle: Some([0, 0, 1, 1]),
        commit: true,
    };
    let names: Vec<&str> = out
        .into_requests()
        .map(|request| match request {
            Request::Enable => "enable",
            Request::Disable => "disable",
            Request::ContentType(content) => {
                assert_eq!(content, TEXT);
                "content"
            }
            Request::Surrounding(sent) => {
                assert_eq!((sent.text.as_str(), sent.cursor), ("a", 1));
                "surrounding"
            }
            Request::CauseOther => "cause",
            Request::CursorRectangle(rectangle) => {
                assert_eq!(rectangle, [0, 0, 1, 1]);
                "rectangle"
            }
            Request::Commit => "commit",
        })
        .collect();
    assert_eq!(
        names,
        [
            "enable",
            "content",
            "surrounding",
            "cause",
            "rectangle",
            "commit"
        ]
    );
    let disable = Outgoing {
        enable: Some(false),
        commit: true,
        ..Outgoing::default()
    };
    let names: Vec<bool> = disable
        .into_requests()
        .map(|request| matches!(request, Request::Disable))
        .collect();
    assert_eq!(names, [true, false], "a disable, then its commit");
}

/// [`enabled`], then the focus moved to another plain field, whose enable is sent as commit 2.
fn moved(preedit_shown: bool) -> TextInputState {
    let mut state = enabled();
    state.preedit_applied(preedit_shown);
    state.focus_moved();
    state.start(Some(TEXT), FieldView::default);
    assert!(state.take_outgoing().is_some(), "the new field's enable");
    state
}

fn committed(edit: Option<&DoneEdit>) -> Option<&str> {
    edit?.commit.as_deref().map(String::as_str)
}

#[test]
fn a_done_from_before_the_move_changes_no_text_of_the_new_field() {
    let mut state = moved(false);
    state.event(preedit("ka", -1, -1), false);
    assert!(
        done(&mut state, 1).is_none(),
        "a preedit of the field before"
    );
    let delete = TextInputSignal::Delete {
        before: 3,
        after: 0,
    };
    state.event(delete, false);
    state.event(commit("the"), false);
    assert!(done(&mut state, 1).is_none(), "a correction there");
}

#[test]
fn the_end_of_a_preedit_the_field_before_kept_is_dropped_once() {
    let mut state = moved(true);
    state.event(preedit("kan", -1, -1), false);
    assert!(done(&mut state, 1).is_none(), "it still composes");
    state.event(commit("kan"), false);
    assert!(done(&mut state, 1).is_none(), "the field before has it");
    state.event(commit("x"), false);
    assert_eq!(committed(done(&mut state, 1).as_ref()), Some("x"));
}

#[test]
fn text_typed_ahead_of_the_move_is_not_lost() {
    let mut state = moved(false);
    for text in ["2", "3"] {
        state.event(commit(text), false);
        let edit = done(&mut state, 1);
        assert_eq!(committed(edit.as_ref()), Some(text), "as a key goes");
    }
    // From the first `done` that knew the new field on, everything is for it.
    state.event(preedit("ka", -1, -1), false);
    assert!(done(&mut state, 2).is_some_and(|edit| edit.preedit.is_some()));
    // A serial that then goes back drops nothing either.
    state.event(preedit("kan", -1, -1), false);
    assert!(done(&mut state, 1).is_some_and(|edit| edit.preedit.is_some()));
}

#[test]
fn a_restart_in_the_same_field_drops_nothing() {
    let mut state = enabled();
    state.start(Some(TEXT), FieldView::default);
    assert!(state.take_outgoing().is_some());
    state.event(commit("a"), false);
    state.event(preedit("b", -1, -1), false);
    let edit = done(&mut state, 1).expect("an older serial, the same field");
    assert_eq!(committed(Some(&edit)), Some("a"));
    assert!(edit.preedit.is_some());
}

#[test]
fn a_move_is_compared_across_the_counts_end() {
    let mut state = enabled();
    state.commits = u32::MAX;
    state.focus_moved();
    state.start(Some(TEXT), FieldView::default);
    assert!(state.take_outgoing().is_some(), "commit 0");
    state.event(preedit("a", -1, -1), false);
    assert!(done(&mut state, u32::MAX).is_none(), "before it");
    state.event(preedit("a", -1, -1), false);
    assert!(done(&mut state, 0).is_some());
}
