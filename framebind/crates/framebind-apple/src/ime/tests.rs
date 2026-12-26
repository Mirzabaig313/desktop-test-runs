//! The text input connection's rules alone: the editor traits, the edit ops, the request
//! encoding and the wipe. The exports' own tests are in `ffi/tests/input.rs`.

use std::mem::{align_of, offset_of, size_of};

use framebind_core::{
    AutofillHint, Capitalize, EnterAction, FlingAxis, ImeEdit, ImeSelection, InputConfig,
    InputKind, MenuAction, PlatformRequest,
};

use super::{
    Request, Traits, WireEditorInfo, WireRect, WireRequest, capped_end, edit, editor_traits,
    encode, is_iphone, is_refused, query_range, refuses_sensitive, wipes,
};
use crate::codes::MAX_IME_QUERY_UNITS;
use crate::codes::{
    CAPITALIZE_NONE, CAPITALIZE_SENTENCES, CAPITALIZE_WORDS, EDIT_ACTION, EDIT_BEGIN_BATCH,
    EDIT_COMMIT, EDIT_COMPOSE, EDIT_END_BATCH, EDIT_FINISH_COMPOSING, EDIT_MENU, EDIT_RESET,
    EDIT_SET_SELECTION, EDITOR_MULTILINE, EDITOR_NO_SUGGESTIONS, EDITOR_NO_WRITING_TOOLS,
    EDITOR_SECURE, KEYBOARD_ASCII, KEYBOARD_DEFAULT, KEYBOARD_EMAIL, KEYBOARD_NUMBERS,
    KEYBOARD_URL, MENU_COPY, MENU_CUT, MENU_PASTE, MENU_SELECT_ALL, REQUEST_CLEAR_CLIPBOARD,
    REQUEST_COPY, REQUEST_HIDE_KEYBOARD, REQUEST_PASTE, REQUEST_RESTART_INPUT,
    REQUEST_SELECTION_CHANGED, REQUEST_SHOW_KEYBOARD, REQUEST_START_INPUT, REQUEST_TRAITS_CHANGED,
    RETURN_DEFAULT, RETURN_DONE, RETURN_GO, RETURN_NEXT, RETURN_SEARCH, RETURN_SEND,
};
use crate::codes::{
    HAPTIC_CONFIRM, HAPTIC_LONG_PRESS, HAPTIC_REJECT, HAPTIC_SELECTION, HAPTIC_TAP,
    HAPTIC_THRESHOLD, HAPTIC_TOGGLE_OFF, HAPTIC_TOGGLE_ON, REQUEST_HAPTIC,
    REQUEST_OPEN_APP_SETTINGS, REQUEST_OPEN_URL, REQUEST_SHARE_TEXT,
};
use crate::fonts::FontEntry;

use crate::test_support::{SECRET_FLAGS, input_config, secret_config, utf16};

#[test]
fn each_kind_maps_to_its_keyboard() {
    let flags = |kind| editor_traits(&input_config(kind)).3;
    let keyboard = |kind| editor_traits(&input_config(kind)).0;
    assert_eq!(keyboard(InputKind::Text), KEYBOARD_DEFAULT);
    assert_eq!(keyboard(InputKind::Multiline), KEYBOARD_DEFAULT);
    assert_eq!(keyboard(InputKind::Email), KEYBOARD_EMAIL);
    assert_eq!(keyboard(InputKind::Url), KEYBOARD_URL);
    assert_eq!(keyboard(InputKind::Number), KEYBOARD_NUMBERS);
    assert_eq!(
        keyboard(InputKind::Secret { revealed: false }),
        KEYBOARD_ASCII
    );
    assert_eq!(flags(InputKind::Text), 0, "a plain field asks for nothing");
    assert_eq!(flags(InputKind::Multiline), EDITOR_MULTILINE);
    assert_eq!(flags(InputKind::Email), 0);
}

#[test]
fn return_key_and_capitals_follow_the_config() {
    let text = |action, capitalize| {
        let traits = editor_traits(&InputConfig::new(InputKind::Text, action, true, capitalize));
        (traits.1, traits.2)
    };
    for (action, code) in [
        (EnterAction::Default, RETURN_DEFAULT),
        (EnterAction::Done, RETURN_DONE),
        (EnterAction::Next, RETURN_NEXT),
        (EnterAction::Go, RETURN_GO),
        (EnterAction::Search, RETURN_SEARCH),
        (EnterAction::Send, RETURN_SEND),
    ] {
        assert_eq!(text(action, Capitalize::None).0, code);
    }
    assert_eq!(text(EnterAction::Done, Capitalize::None).1, CAPITALIZE_NONE);
    assert_eq!(
        text(EnterAction::Done, Capitalize::Sentences).1,
        CAPITALIZE_SENTENCES
    );
    assert_eq!(
        text(EnterAction::Done, Capitalize::Words).1,
        CAPITALIZE_WORDS
    );
}

#[test]
fn email_and_url_capitalize_nothing() {
    for kind in [InputKind::Email, InputKind::Url, InputKind::Number] {
        let traits = editor_traits(&InputConfig::new(
            kind,
            EnterAction::Next,
            true,
            Capitalize::Words,
        ));
        assert_eq!(traits.2, CAPITALIZE_NONE, "{kind:?}");
    }
}

#[test]
fn a_multiline_return_key_is_a_newline() {
    // Return types a line break in a multi-line field, so its key is the default one.
    let traits = editor_traits(&InputConfig::new(
        InputKind::Multiline,
        EnterAction::Send,
        true,
        Capitalize::Sentences,
    ));
    assert_eq!(traits.1, RETURN_DEFAULT);
    assert_eq!(
        traits.2, CAPITALIZE_SENTENCES,
        "capitals still follow the config"
    );
}

#[test]
fn suggestions_off_sets_the_flag() {
    let traits = editor_traits(&InputConfig::new(
        InputKind::Text,
        EnterAction::Default,
        false,
        Capitalize::None,
    ));
    assert_eq!(traits.3, EDITOR_NO_SUGGESTIONS);
}

#[test]
fn a_secret_is_secure_masked_and_revealed() {
    for revealed in [false, true] {
        let traits = editor_traits(&secret_config(revealed));
        assert_eq!(traits.0, KEYBOARD_ASCII, "revealed {revealed}");
        assert_eq!(traits.2, CAPITALIZE_NONE, "revealed {revealed}");
        assert_eq!(traits.3, SECRET_FLAGS, "revealed {revealed}");
    }
    assert_eq!(
        editor_traits(&secret_config(false)),
        editor_traits(&secret_config(true)),
        "a reveal changes no trait"
    );
}

#[test]
fn a_secret_ignores_its_suggestions_and_capitals() {
    let asking = InputConfig::new(
        InputKind::Secret { revealed: true },
        EnterAction::Done,
        true,
        Capitalize::Words,
    );
    let traits = editor_traits(&asking);
    assert_eq!(traits.2, CAPITALIZE_NONE);
    assert_eq!(traits.3, SECRET_FLAGS);
    assert_eq!(
        traits.1, RETURN_DONE,
        "its return key is still the config's"
    );
}

#[test]
fn a_secret_turns_writing_tools_off() {
    for revealed in [false, true] {
        assert_ne!(
            editor_traits(&secret_config(revealed)).3 & EDITOR_NO_WRITING_TOOLS,
            0
        );
    }
}

#[test]
fn a_plain_field_keeps_writing_tools() {
    for kind in [
        InputKind::Text,
        InputKind::Multiline,
        InputKind::Email,
        InputKind::Url,
        InputKind::Number,
    ] {
        for suggestions in [true, false] {
            let traits = editor_traits(&InputConfig::new(
                kind,
                EnterAction::Default,
                suggestions,
                Capitalize::None,
            ));
            assert_eq!(
                traits.3 & EDITOR_NO_WRITING_TOOLS,
                0,
                "{kind:?} {suggestions}"
            );
            assert_eq!(traits.3 & EDITOR_SECURE, 0, "{kind:?} {suggestions}");
        }
    }
}

#[test]
fn each_op_decodes_or_refuses() {
    let a = utf16("a");
    let text = Some(a.as_slice());
    assert_eq!(
        edit(EDIT_COMMIT, text, 1, 0),
        Some(ImeEdit::Commit {
            text: "a".to_owned(),
            cursor: 1
        })
    );
    assert_eq!(
        edit(EDIT_COMPOSE, text, -1, 0),
        Some(ImeEdit::Compose {
            text: "a".to_owned(),
            cursor: -1
        })
    );
    assert_eq!(
        edit(EDIT_FINISH_COMPOSING, None, 0, 0),
        Some(ImeEdit::FinishComposing)
    );
    assert_eq!(
        edit(EDIT_SET_SELECTION, None, 1, 2),
        Some(ImeEdit::SetSelection { start: 1, end: 2 })
    );
    assert_eq!(
        edit(EDIT_BEGIN_BATCH, None, 0, 0),
        Some(ImeEdit::BeginBatch)
    );
    assert_eq!(edit(EDIT_END_BATCH, None, 0, 0), Some(ImeEdit::EndBatch));
    assert_eq!(edit(EDIT_RESET, None, 0, 0), Some(ImeEdit::Reset));
    // Android's region and surrounding deletes are never sent by iOS: refused.
    for op in [2, 4, 5] {
        assert_eq!(edit(op, text, 1, 1), None, "op {op}");
    }
    for op in [-1, 12, 13, i32::MAX, i32::MIN] {
        assert_eq!(edit(op, text, 1, 1), None, "op {op}");
    }
}

#[test]
fn actions_and_menus_decode_or_refuse() {
    for (code, action) in [
        (RETURN_DEFAULT, EnterAction::Default),
        (RETURN_DONE, EnterAction::Done),
        (RETURN_NEXT, EnterAction::Next),
        (RETURN_GO, EnterAction::Go),
        (RETURN_SEARCH, EnterAction::Search),
        (RETURN_SEND, EnterAction::Send),
    ] {
        assert_eq!(
            edit(EDIT_ACTION, None, i64::from(code), 0),
            Some(ImeEdit::Action(action))
        );
    }
    for (code, menu) in [
        (MENU_CUT, MenuAction::Cut),
        (MENU_COPY, MenuAction::Copy),
        (MENU_PASTE, MenuAction::Paste),
        (MENU_SELECT_ALL, MenuAction::SelectAll),
    ] {
        assert_eq!(
            edit(EDIT_MENU, None, i64::from(code), 0),
            Some(ImeEdit::Menu(menu))
        );
    }
    for bad in [-1, 6, 9, i64::MAX, i64::MIN, i64::from(u32::MAX)] {
        assert_eq!(edit(EDIT_ACTION, None, bad, 0), None, "action {bad}");
    }
    for bad in [-1, 4, 10, i64::MAX, i64::MIN] {
        assert_eq!(edit(EDIT_MENU, None, bad, 0), None, "menu {bad}");
    }
}

#[test]
fn edit_refuses_lone_surrogates() {
    for lone in [[0xD800_u16], [0xDBFF], [0xDC00], [0xDFFF]] {
        for op in [EDIT_COMMIT, EDIT_COMPOSE] {
            assert_eq!(
                edit(op, Some(&lone), 1, 0),
                None,
                "op {op} unit {:#x}",
                lone[0]
            );
        }
    }
    // A pair is not lone.
    let pair = utf16("😀");
    assert!(edit(EDIT_COMMIT, Some(&pair), 1, 0).is_some());
    // The second half first is lone twice.
    assert_eq!(edit(EDIT_COMMIT, Some(&[0xDC00, 0xD800]), 1, 0), None);
}

#[test]
fn edit_refuses_negative_offsets() {
    assert_eq!(edit(EDIT_SET_SELECTION, None, -1, 3), None);
    assert_eq!(edit(EDIT_SET_SELECTION, None, 0, -1), None);
    assert_eq!(edit(EDIT_SET_SELECTION, None, i64::MIN, i64::MIN), None);
    assert!(
        edit(EDIT_SET_SELECTION, None, 0, 0).is_some(),
        "zero is a caret at the start"
    );
}

#[test]
fn edit_refuses_a_reversed_selection() {
    // The text system's ranges are ordered, and a reversed one is not one it makes.
    assert_eq!(edit(EDIT_SET_SELECTION, None, 3, 2), None);
    assert!(edit(EDIT_SET_SELECTION, None, 2, 2).is_some());
}

#[test]
fn edit_refuses_a_cursor_outside_i32() {
    let a = utf16("a");
    for cursor in [
        i64::from(i32::MAX) + 1,
        i64::from(i32::MIN) - 1,
        i64::MAX,
        i64::MIN,
    ] {
        for op in [EDIT_COMMIT, EDIT_COMPOSE] {
            assert_eq!(
                edit(op, Some(&a), cursor, 0),
                None,
                "op {op} cursor {cursor}"
            );
        }
    }
    assert!(edit(EDIT_COMMIT, Some(&a), i64::from(i32::MAX), 0).is_some());
    assert!(edit(EDIT_COMMIT, Some(&a), i64::from(i32::MIN), 0).is_some());
}

#[test]
fn edit_refuses_missing_and_long_text() {
    assert_eq!(
        edit(EDIT_COMMIT, None, 1, 0),
        None,
        "a commit needs its text"
    );
    assert_eq!(
        edit(EDIT_COMPOSE, None, 1, 0),
        None,
        "a compose needs its text"
    );
    let empty: [u16; 0] = [];
    assert!(
        edit(EDIT_COMMIT, Some(&empty), 1, 0).is_some(),
        "empty text deletes"
    );
    assert!(
        edit(EDIT_COMPOSE, Some(&empty), 1, 0).is_some(),
        "empty text cancels"
    );
    let at_cap = vec![0x61_u16; framebind_host::utf16::MAX_TEXT_UNITS];
    assert!(edit(EDIT_COMMIT, Some(&at_cap), 1, 0).is_some());
    let over = vec![0x61_u16; framebind_host::utf16::MAX_TEXT_UNITS + 1];
    assert_eq!(edit(EDIT_COMMIT, Some(&over), 1, 0), None);
}

#[test]
fn an_op_without_text_ignores_the_text() {
    let lone = [0xD800_u16];
    assert_eq!(
        edit(EDIT_BEGIN_BATCH, Some(&lone), 0, 0),
        Some(ImeEdit::BeginBatch)
    );
    assert_eq!(edit(EDIT_RESET, Some(&lone), 0, 0), Some(ImeEdit::Reset));
}

/// A selection of `start..end` with no composing range.
fn selection(start: usize, end: usize) -> ImeSelection {
    ImeSelection {
        start,
        end,
        composing: None,
    }
}

fn start_input(kind: InputKind, focus_moved: bool) -> PlatformRequest {
    PlatformRequest::StartInput {
        config: input_config(kind),
        selection: ImeSelection {
            start: 2,
            end: 5,
            composing: Some((1, 6)),
        },
        len_utf16: 9,
        focus_moved,
    }
}

#[test]
fn each_request_encodes_its_numbers() {
    let mut last = None;
    let mut encoded = |request| encode(request, &mut last, None).expect("an encoded request");
    let start = encoded(start_input(InputKind::Text, true));
    assert_eq!(start.kind, REQUEST_START_INPUT);
    assert_eq!(start.numbers, [2, 5, 1, 6]);
    let restart = encoded(start_input(InputKind::Text, false));
    assert_eq!(restart.kind, REQUEST_RESTART_INPUT);
    assert_eq!(restart.numbers, [2, 5, 1, 6]);
    let moved = encoded(PlatformRequest::SelectionChanged(selection(3, 3)));
    assert_eq!(moved.kind, REQUEST_SELECTION_CHANGED);
    assert_eq!(
        moved.numbers,
        [3, 3, -1, -1],
        "no composing range is -1 and -1"
    );
    assert_eq!(
        encoded(PlatformRequest::HideKeyboard).kind,
        REQUEST_HIDE_KEYBOARD
    );
    assert_eq!(
        encoded(PlatformRequest::ShowKeyboard).kind,
        REQUEST_SHOW_KEYBOARD
    );
    assert_eq!(encoded(PlatformRequest::Paste).kind, REQUEST_PASTE);
    let copy = encoded(PlatformRequest::Copy {
        text: "abc".to_owned(),
        sensitive: true,
        serial: 7,
    });
    assert_eq!(copy.kind, REQUEST_COPY);
    assert_eq!(copy.numbers, [1, 7, 0, 0], "sensitive, then the serial");
    assert_eq!(copy.text.as_deref(), Some("abc"));
    let plain = encoded(PlatformRequest::Copy {
        text: String::new(),
        sensitive: false,
        serial: 8,
    });
    assert_eq!(plain.numbers, [0, 8, 0, 0]);
    let clear = encoded(PlatformRequest::ClearClipboard { serial: 9 });
    assert_eq!(clear.kind, REQUEST_CLEAR_CLIPBOARD);
    assert_eq!(clear.numbers, [0, 9, 0, 0]);
}

#[test]
fn a_huge_serial_saturates() {
    let mut last = None;
    let clear = encode(
        PlatformRequest::ClearClipboard { serial: u64::MAX },
        &mut last,
        None,
    )
    .expect("an encoded request");
    assert_eq!(clear.numbers[1], i64::MAX);
}

#[test]
fn a_platform_fling_is_not_encoded() {
    // `framebind_host` keeps the decay on Apple, so these never come; if one did it is dropped.
    let id = framebind_core::FlingId::new(1).expect("a valid id");
    let mut last = None;
    let start = PlatformRequest::FlingStart {
        id,
        speed: 100.0,
        axis: FlingAxis::Vertical,
    };
    assert!(encode(start, &mut last, None).is_none());
    assert!(encode(PlatformRequest::FlingStop { id }, &mut last, None).is_none());
}

#[test]
fn changed_traits_set_the_flag() {
    let mut last: Option<Traits> = None;
    let flag = |request: &Request| request.flags & REQUEST_TRAITS_CHANGED != 0;
    let first = encode(start_input(InputKind::Text, true), &mut last, None).expect("encoded");
    assert!(flag(&first), "the first start has no earlier traits");
    let email = encode(start_input(InputKind::Email, true), &mut last, None).expect("encoded");
    assert!(flag(&email), "another keyboard");
    let restart = encode(start_input(InputKind::Url, false), &mut last, None).expect("encoded");
    assert!(flag(&restart), "a restart on a changed keyboard");
    assert_eq!(
        last,
        Some(editor_traits(&input_config(InputKind::Url))),
        "the last ones are remembered"
    );
}

#[test]
fn another_hint_sets_the_flag() {
    let mut last: Option<Traits> = None;
    let mut start = |hint: Option<AutofillHint>| {
        let mut request = start_input(InputKind::Text, false);
        if let PlatformRequest::StartInput { config, .. } = &mut request {
            config.autofill = hint;
        }
        let request = encode(request, &mut last, None).expect("encoded");
        request.flags & REQUEST_TRAITS_CHANGED != 0
    };
    start(None);
    assert!(!start(None), "no hint before or after");
    assert!(start(Some(AutofillHint::Username)));
    assert!(!start(Some(AutofillHint::Username)), "the same hint");
    assert!(start(None), "the hint went");
}

#[test]
fn unchanged_traits_leave_the_flag_clear() {
    let mut last: Option<Traits> = None;
    let flag = |request: &Request| request.flags & REQUEST_TRAITS_CHANGED != 0;
    encode(start_input(InputKind::Text, true), &mut last, None).expect("encoded");
    let again = encode(start_input(InputKind::Text, false), &mut last, None).expect("encoded");
    assert!(!flag(&again));
    // A reveal changes no trait, so a restart for it sets nothing.
    encode(
        start_input(InputKind::Secret { revealed: false }, true),
        &mut last,
        None,
    )
    .expect("encoded");
    let reveal = encode(
        start_input(InputKind::Secret { revealed: true }, false),
        &mut last,
        None,
    )
    .expect("encoded");
    assert!(!flag(&reveal));
    // Other requests never carry the flag.
    let moved = encode(
        PlatformRequest::SelectionChanged(selection(1, 1)),
        &mut last,
        None,
    )
    .expect("encoded");
    assert_eq!(moved.flags, 0);
}

#[test]
fn a_secret_requests_debug_has_no_length() {
    // Lengths that no other number of the output can be.
    let marker = PlatformRequest::StartInput {
        config: secret_config(false),
        selection: ImeSelection {
            start: 4321,
            end: 4321,
            composing: None,
        },
        len_utf16: 8765,
        focus_moved: true,
    };
    let mut last = None;
    let start = encode(marker, &mut last, None).expect("encoded");
    let shown = format!("{start:?}");
    assert!(
        !shown.contains("4321") && !shown.contains("8765"),
        "{shown}"
    );
    // A secret field's selection change is known only by the config the host reads.
    let masked = secret_config(true);
    let moved = encode(
        PlatformRequest::SelectionChanged(selection(6543, 6543)),
        &mut last,
        Some(&masked),
    )
    .expect("encoded");
    let shown = format!("{moved:?}");
    assert!(!shown.contains("6543"), "{shown}");
    // The kind stays, so a log shows what happened.
    assert!(shown.contains("kind"), "{shown}");
    // A field of a plain kind shows its numbers.
    let plain = encode(
        PlatformRequest::SelectionChanged(selection(6543, 6543)),
        &mut last,
        Some(&input_config(InputKind::Text)),
    )
    .expect("encoded");
    assert!(format!("{plain:?}").contains("6543"));
}

#[test]
fn a_sensitive_copy_debug_shows_no_length() {
    let mut last = None;
    let text = "hunter2-marker";
    let sensitive = encode(
        PlatformRequest::Copy {
            text: text.to_owned(),
            sensitive: true,
            serial: 1,
        },
        &mut last,
        None,
    )
    .expect("encoded");
    let shown = format!("{sensitive:?}");
    assert!(
        !shown.contains("hunter2") && !shown.contains(&text.len().to_string()),
        "{shown}"
    );
    let plain = encode(
        PlatformRequest::Copy {
            text: text.to_owned(),
            sensitive: false,
            serial: 2,
        },
        &mut last,
        None,
    )
    .expect("encoded");
    let shown = format!("{plain:?}");
    assert!(
        !shown.contains("hunter2"),
        "a copy's text is never shown: {shown}"
    );
    assert!(
        shown.contains(&text.len().to_string()),
        "a plain copy shows its length: {shown}"
    );
}

#[test]
fn a_typed_commit_debug_shows_no_text() {
    // The edit a shell makes of a password: `ImeEdit`'s own `Debug` shows lengths only.
    let typed = utf16("hunter2-marker");
    let edit = edit(EDIT_COMMIT, Some(&typed), 1, 0).expect("a commit");
    let shown = format!("{edit:?}");
    assert!(!shown.contains("hunter2"), "{shown}");
}

#[test]
fn request_text_is_wiped_on_drop() {
    let before = wipes();
    let mut last = None;
    let copy = encode(
        PlatformRequest::Copy {
            text: "secret".to_owned(),
            sensitive: true,
            serial: 1,
        },
        &mut last,
        None,
    )
    .expect("encoded");
    drop(copy);
    assert_eq!(wipes() - before, 1, "a request with a text wipes it");
    let before = wipes();
    drop(encode(PlatformRequest::Paste, &mut last, None).expect("encoded"));
    assert_eq!(wipes() - before, 0, "a request with none wipes nothing");
}

#[test]
fn a_wipe_empties_the_string_and_counts() {
    let before = wipes();
    let mut text = "secret".to_owned();
    super::wipe(&mut text);
    assert!(
        text.is_empty(),
        "zeroize clears the string after it zeroes the bytes"
    );
    assert_eq!(wipes() - before, 1);
}

#[test]
fn wire_structs_have_the_header_layout() {
    let header = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h"
    ))
    .expect("the header is readable");
    let squeezed: String = header.split_whitespace().collect();
    for line in [
        format!("sizeof(FramebindRequest)=={}", size_of::<WireRequest>()),
        format!(
            "offsetof(FramebindRequest,flags)=={}",
            offset_of!(WireRequest, flags)
        ),
        format!(
            "offsetof(FramebindRequest,numbers)=={}",
            offset_of!(WireRequest, numbers)
        ),
        format!(
            "offsetof(FramebindRequest,text_units)=={}",
            offset_of!(WireRequest, text_units)
        ),
        format!(
            "sizeof(FramebindEditorInfo)=={}",
            size_of::<WireEditorInfo>()
        ),
        format!(
            "offsetof(FramebindEditorInfo,flags)=={}",
            offset_of!(WireEditorInfo, flags)
        ),
        format!(
            "offsetof(FramebindEditorInfo,selection_start)=={}",
            offset_of!(WireEditorInfo, selection_start)
        ),
        format!(
            "offsetof(FramebindEditorInfo,composing_start)=={}",
            offset_of!(WireEditorInfo, composing_start)
        ),
        format!(
            "offsetof(FramebindEditorInfo,len_utf16)=={}",
            offset_of!(WireEditorInfo, len_utf16)
        ),
    ] {
        assert!(squeezed.contains(&line), "the header asserts {line}");
    }
    for line in [
        format!("sizeof(FramebindRect)=={}", size_of::<WireRect>()),
        format!(
            "FRAMEBIND_ALIGNOF(FramebindRect)=={}",
            align_of::<WireRect>()
        ),
        format!("offsetof(FramebindRect,y)=={}", offset_of!(WireRect, y)),
        format!("offsetof(FramebindRect,w)=={}", offset_of!(WireRect, w)),
        format!("offsetof(FramebindRect,h)=={}", offset_of!(WireRect, h)),
    ] {
        assert!(squeezed.contains(&line), "the header asserts {line}");
    }
    assert_eq!(offset_of!(WireRect, x), 0);
    assert_eq!(size_of::<WireRect>(), 16);
    assert_eq!(align_of::<WireRect>(), 4);
    assert_eq!(size_of::<WireRequest>(), 48);
    assert_eq!(size_of::<WireEditorInfo>(), 56);
    // The font entry's layout stays as it was (this task adds no field to it).
    assert_eq!(size_of::<FontEntry>(), 40);
}

#[test]
fn query_ranges_refuse_negative_offsets() {
    assert_eq!(query_range(-1, 3), None);
    assert_eq!(query_range(0, -1), None);
    assert_eq!(query_range(i64::MIN, i64::MIN), None);
    assert_eq!(query_range(0, 0), Some((0, 0)));
    assert_eq!(query_range(2, 5), Some((2, 5)));
}

#[test]
fn a_reversed_query_range_is_refused() {
    assert_eq!(query_range(5, 4), None);
    assert_eq!(query_range(i64::MAX, 0), None);
}

#[test]
fn huge_query_offsets_are_kept_for_the_core() {
    // The core holds offsets past the text to it; the check only refuses what is not a range.
    let max = usize::try_from(i64::MAX).expect("a 64-bit target");
    assert_eq!(query_range(0, i64::MAX), Some((0, max)));
    assert_eq!(query_range(i64::MAX, i64::MAX), Some((max, max)));
}

#[test]
fn a_long_text_query_is_capped() {
    assert_eq!(capped_end(0, 10), 10);
    assert_eq!(capped_end(0, MAX_IME_QUERY_UNITS), MAX_IME_QUERY_UNITS);
    assert_eq!(capped_end(0, MAX_IME_QUERY_UNITS + 1), MAX_IME_QUERY_UNITS);
    assert_eq!(capped_end(7, usize::MAX), 7 + MAX_IME_QUERY_UNITS);
    assert_eq!(capped_end(usize::MAX - 1, usize::MAX), usize::MAX);
}

#[test]
fn the_cap_is_androids_number() {
    // The twins carry one number: Android's `MAX_QUERY_UNITS` (`framebind-android/src/ime`).
    assert_eq!(MAX_IME_QUERY_UNITS, 32 * 1024);
}

#[test]
fn sensitive_copies_are_refused_off_the_iphone() {
    assert!(refuses_sensitive(false, true), "off the iPhone");
    assert!(
        !refuses_sensitive(false, false),
        "a plain copy off the iPhone"
    );
    assert!(!refuses_sensitive(true, true), "on the iPhone");
    assert!(
        !refuses_sensitive(true, false),
        "a plain copy on the iPhone"
    );
}

#[test]
fn refused_requests_are_sensitive_copies_and_clears() {
    let encoded = |r: PlatformRequest| encode(r, &mut None, None).expect("an encoded request");
    let copy = |sensitive: bool| {
        encoded(PlatformRequest::Copy {
            text: "abc".to_owned(),
            sensitive,
            serial: 3,
        })
    };
    let clear = encoded(PlatformRequest::ClearClipboard { serial: 3 });
    let paste = encoded(PlatformRequest::Paste);
    // Off the iPhone every clear belongs to a refused copy: only a sensitive copy queues one.
    assert!(is_refused(&copy(true), false));
    assert!(is_refused(&clear, false));
    assert!(!is_refused(&copy(false), false));
    assert!(!is_refused(&paste, false));
    for request in [copy(true), clear, copy(false), paste] {
        assert!(!is_refused(&request, true), "the iPhone refuses none");
    }
}

#[test]
fn only_a_told_iphone_device_hands_over() {
    assert!(
        is_iphone(true, Some(true)),
        "the device target, told it is an iPhone"
    );
    // An iPhone build on a Mac ("Designed for iPhone", PlayCover) is told it is not one.
    assert!(!is_iphone(true, Some(false)));
    assert!(!is_iphone(true, None), "not told: not an iPhone");
    for told in [Some(true), Some(false), None] {
        assert!(!is_iphone(false, told), "another target: {told:?}");
    }
}

#[test]
fn a_field_without_copy_keeps_its_text_from_the_system() {
    let plain = InputConfig::new(
        InputKind::Text,
        EnterAction::Done,
        true,
        Capitalize::Sentences,
    );
    let (keyboard, return_key, capitalize, flags, content) = editor_traits(&plain);
    assert_eq!(flags, 0, "an ordinary field asks for nothing");
    assert_eq!(
        editor_traits(&plain.with_copy_allowed(false)),
        (
            keyboard,
            return_key,
            capitalize,
            EDITOR_NO_WRITING_TOOLS | EDITOR_NO_SUGGESTIONS,
            content
        ),
        "no secure entry: it is no secret"
    );
}

#[test]
fn host_actions_encode_their_fixed_codes() {
    // Android's numbers (`framebind-android`'s `ime::request`): 10 to 13, and a haptic's kind
    // in the first number, 0 to 7 in `Haptic`'s order.
    assert_eq!(
        (REQUEST_OPEN_URL, REQUEST_SHARE_TEXT, REQUEST_HAPTIC),
        (10, 11, 12)
    );
    assert_eq!(REQUEST_OPEN_APP_SETTINGS, 13);
    let mut last = None;
    let url = encode(
        PlatformRequest::OpenUrl {
            url: "https://example.org/a?b#c".into(),
        },
        &mut last,
        None,
    )
    .expect("a link is carried out");
    assert_eq!(url.kind, REQUEST_OPEN_URL);
    assert_eq!((url.flags, url.numbers), (0, [0; 4]));
    assert_eq!(url.text.as_deref(), Some("https://example.org/a?b#c"));
    let share = encode(
        PlatformRequest::ShareText {
            text: "héllo\nworld".into(),
        },
        &mut last,
        None,
    )
    .expect("a share is carried out");
    assert_eq!(share.kind, REQUEST_SHARE_TEXT);
    assert_eq!((share.flags, share.numbers), (0, [0; 4]));
    assert_eq!(share.text.as_deref(), Some("héllo\nworld"));
    let settings = encode(PlatformRequest::OpenAppSettings, &mut last, None).expect("encoded");
    assert_eq!(settings.kind, REQUEST_OPEN_APP_SETTINGS);
    assert_eq!((settings.numbers, settings.text.is_none()), ([0; 4], true));
    assert_eq!(last, None, "no traits were told");
}

#[test]
fn each_haptic_has_its_number() {
    use framebind_core::Haptic;
    let kinds = [
        (Haptic::Tap, HAPTIC_TAP),
        (Haptic::LongPress, HAPTIC_LONG_PRESS),
        (Haptic::Selection, HAPTIC_SELECTION),
        (Haptic::ToggleOn, HAPTIC_TOGGLE_ON),
        (Haptic::ToggleOff, HAPTIC_TOGGLE_OFF),
        (Haptic::Confirm, HAPTIC_CONFIRM),
        (Haptic::Reject, HAPTIC_REJECT),
        (Haptic::Threshold, HAPTIC_THRESHOLD),
    ];
    for (number, (kind, code)) in kinds.into_iter().enumerate() {
        assert_eq!(code, i64::try_from(number).expect("small"), "{kind:?}");
        let request = encode(PlatformRequest::Haptic(kind), &mut None, None).expect("encoded");
        assert_eq!(request.kind, REQUEST_HAPTIC);
        assert_eq!(request.numbers, [code, 0, 0, 0], "{kind:?}");
        assert!(request.text.is_none());
    }
}

#[test]
fn a_bad_link_is_refused_and_wiped() {
    let long = format!(
        "https://example.org/{}",
        "a".repeat(framebind_core::MAX_URL_BYTES)
    );
    let refused = [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "HTTPS://example.org",
        "https//example.org",
        "",
        "https://example.org/a b",
        "https://example.org/\n",
        "https://example.org/\u{7f}",
        "https://exämple.org",
        // A `\\` is no character of a link: one parser reads `a.b` as the host, another `evil.org`.
        "https://a.b\\@evil.org/",
        "mailto:a\\b@c.d",
        // A web link names a host.
        "https:",
        "https:example.org",
        "https:/example.org",
        "https://",
        "https:///path",
        "https://?q=1",
        "http://user@/",
        "http://:8080/",
        "http:file:///etc/passwd",
        "https://[::1",
        "https://[]:8443/",
        long.as_str(),
    ];
    for url in refused {
        let before = wipes();
        let request = PlatformRequest::OpenUrl { url: url.into() };
        assert!(encode(request, &mut None, None).is_none(), "{url:?}");
        assert_eq!(wipes() - before, 1, "the refused link is wiped: {url:?}");
    }
    for url in [
        "http://a.b",
        "https://user@example.org:8443/",
        "https://[2001:db8::1]:8443/",
        "https://a.b?q=1",
        "mailto:a@b.c",
        "tel:+15550100",
    ] {
        let request = PlatformRequest::OpenUrl { url: url.into() };
        assert!(encode(request, &mut None, None).is_some(), "{url:?}");
    }
}

#[test]
fn a_bad_share_is_refused_and_wiped() {
    let long = "a".repeat(framebind_core::MAX_SHARE_TEXT_BYTES + 1);
    for text in ["", "a\0b", long.as_str()] {
        let before = wipes();
        let request = PlatformRequest::ShareText { text: text.into() };
        assert!(encode(request, &mut None, None).is_none());
        assert_eq!(wipes() - before, 1, "the refused text is wiped");
    }
    let most = "a".repeat(framebind_core::MAX_SHARE_TEXT_BYTES);
    assert!(encode(PlatformRequest::ShareText { text: most }, &mut None, None).is_some());
}

#[test]
fn no_unknown_kind_is_produced() {
    // Every kind `encode` hands the shell is one the header names; flings are never handed.
    let named = [
        REQUEST_START_INPUT,
        REQUEST_HIDE_KEYBOARD,
        REQUEST_SELECTION_CHANGED,
        REQUEST_COPY,
        REQUEST_CLEAR_CLIPBOARD,
        REQUEST_PASTE,
        REQUEST_SHOW_KEYBOARD,
        REQUEST_RESTART_INPUT,
        REQUEST_OPEN_URL,
        REQUEST_SHARE_TEXT,
        REQUEST_HAPTIC,
        REQUEST_OPEN_APP_SETTINGS,
    ];
    let requests = [
        start_input(InputKind::Text, true),
        start_input(InputKind::Text, false),
        PlatformRequest::ShowKeyboard,
        PlatformRequest::HideKeyboard,
        PlatformRequest::SelectionChanged(selection(1, 1)),
        PlatformRequest::Copy {
            text: "x".into(),
            sensitive: false,
            serial: 1,
        },
        PlatformRequest::ClearClipboard { serial: 1 },
        PlatformRequest::Paste,
        PlatformRequest::OpenUrl {
            url: "https://a.b".into(),
        },
        PlatformRequest::ShareText { text: "x".into() },
        PlatformRequest::Haptic(framebind_core::Haptic::Threshold),
        PlatformRequest::OpenAppSettings,
    ];
    let mut last = None;
    for request in requests {
        let encoded = encode(request, &mut last, None).expect("encoded");
        assert!(named.contains(&encoded.kind), "{}", encoded.kind);
    }
}
