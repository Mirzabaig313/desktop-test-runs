//! Keyboard (IME) tests: edits and text queries, secrets, paste, cut, bad JNI values and the
//! platform requests.

use super::*;
use crate::test_support::heap;

#[test]
fn host_ime_round_trip() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("hé👍")), 1, 0));
    assert_eq!(host.ime_text(ime::TEXT_BEFORE, 10).as_deref(), Some("hé👍"));
    assert_eq!(host.ime_text(ime::TEXT_AFTER, 10).as_deref(), Some(""));
    assert_eq!(
        host.ime_text(ime::TEXT_SELECTED, 0),
        None,
        "nothing selected"
    );
    assert_eq!(
        host.editor_info(),
        Some([
            ime::TYPE_CLASS_TEXT | ime::TYPE_TEXT_FLAG_CAP_SENTENCES,
            ime::IME_FLAG_NO_EXTRACT_UI | ime::IME_FLAG_NO_FULLSCREEN,
            4,
            4
        ]),
        "the caret after the emoji's two units"
    );

    // A hardware Backspace takes the emoji whole.
    assert!(host.key(ime::KEYCODE_DEL, 0, 0, false, false).handled);
    assert_eq!(text_of(&mut host, buffer), "hé");
    const KEYCODE_BACK: i32 = 4;
    assert!(
        !host.key(KEYCODE_BACK, 0, 0, false, false).handled,
        "Back is the platform's"
    );
    assert!(host.paste(&utf16(" ok")));
    assert_eq!(text_of(&mut host, buffer), "hé ok");
}

#[test]
fn secret_round_trip_never_hands_its_text_back() {
    let (mut host, _probe, buffer) = focused_field(true);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("p👍")), 1, 0));
    assert_eq!(text_of(&mut host, buffer), "p👍");
    assert_eq!(host.ime_text(ime::TEXT_BEFORE, 10).as_deref(), Some("•••"));
    assert!(host.ime_edit(ime::OP_MENU, None, ime::MENU_SELECT_ALL, 0));
    assert_eq!(host.ime_text(ime::TEXT_SELECTED, 0).as_deref(), Some("•••"));
    let [input, options, start, end] = host.editor_info().expect("a focused field");
    assert_eq!(
        input,
        ime::TYPE_CLASS_TEXT
            | ime::TYPE_TEXT_VARIATION_PASSWORD
            | ime::TYPE_TEXT_FLAG_NO_SUGGESTIONS
    );
    assert_ne!(options & ime::IME_FLAG_NO_PERSONALIZED_LEARNING, 0);
    assert_eq!((start, end), (0, 3));

    // A masked secret never copies or cuts, from the keyboard's menu either.
    drain(&mut host);
    host.ime_edit(ime::OP_MENU, None, ime::MENU_COPY, 0);
    host.ime_edit(ime::OP_MENU, None, ime::MENU_CUT, 0);
    let kinds: Vec<_> = drain(&mut host).into_iter().map(|r| r.kind).collect();
    assert!(!kinds.contains(&ime::REQUEST_COPY), "{kinds:?}");
    assert_eq!(text_of(&mut host, buffer), "p👍");
}

/// Kotlin gives haptic feedback when a paste returns false (F-M7), so with a field focused
/// false must mean the clip was refused: over the JNI limit, or not valid UTF-16. A
/// refused clip pastes nothing, not even the part that would fit. An empty clip, or one
/// exactly at the limit, is taken.
#[test]
fn paste_returns_false_only_for_a_refused_clip() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("ab")), 1, 0));
    assert!(host.ime_edit(ime::OP_SET_SELECTION, None, 1, 1));

    assert!(!host.paste(&vec![0x78; framebind_host::utf16::MAX_TEXT_UNITS + 1]));
    assert!(!host.paste(&[0x78, 0xD800]));
    assert_eq!(text_of(&mut host, buffer), "ab");

    assert!(host.paste(&[]), "an empty clip is no refusal");
    assert_eq!(text_of(&mut host, buffer), "ab");
    assert!(host.paste(&vec![0x78; framebind_host::utf16::MAX_TEXT_UNITS]));
    let text = text_of(&mut host, buffer);
    assert_eq!(text.len(), framebind_host::utf16::MAX_TEXT_UNITS + 2);
    assert!(text.starts_with("ax") && text.ends_with("xb"));
}

#[test]
fn cut_deletes_once_the_platform_confirms_the_copy() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("abc")), 1, 0));
    assert!(host.ime_edit(ime::OP_MENU, None, ime::MENU_SELECT_ALL, 0));
    drain(&mut host);
    host.ime_edit(ime::OP_MENU, None, ime::MENU_CUT, 0);
    let copy = drain(&mut host)
        .into_iter()
        .find(|r| r.kind == ime::REQUEST_COPY)
        .expect("a copy");
    assert_eq!(copy.text.as_deref(), Some("abc"));
    let numbers = copy.numbers();
    let serial = numbers[ime::SLOT_COPY_SERIAL];
    assert_eq!(numbers[ime::SLOT_COPY_SENSITIVE], 0, "not sensitive");
    // Until Kotlin says the clip is set, the text stays: a copy that failed (a clip too
    // large for the system) loses nothing.
    assert_eq!(text_of(&mut host, buffer), "abc");
    assert!(!host.copied(-1));
    assert!(!host.copied(serial + 1));
    assert_eq!(text_of(&mut host, buffer), "abc");
    assert!(host.copied(serial));
    assert_eq!(text_of(&mut host, buffer), "");
}

#[test]
fn jni_rejects_bad_values() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("abc")), 1, 0));
    assert!(host.ime_edit(ime::OP_SET_SELECTION, None, 1, 2));
    let before = (text_of(&mut host, buffer), host.editor_info());

    let x = utf16("x");
    let lone_high = [0x61, 0xD800];
    let lone_low = [0xDC00, 0x61];
    let long = vec![0x61; framebind_host::utf16::MAX_TEXT_UNITS + 1];
    let calls: [(i32, Option<&[u16]>, i32, i32); 19] = [
        (12, Some(&x), 1, 0),
        (-1, Some(&x), 1, 0),
        (i32::MAX, None, 0, 0),
        (ime::OP_COMMIT, None, 1, 0),
        (ime::OP_COMMIT, Some(&lone_high), 1, 0),
        (ime::OP_COMPOSE, Some(&lone_low), 1, 0),
        (ime::OP_COMMIT, Some(&long), 1, 0),
        (ime::OP_COMPOSE_REGION, None, -1, 2),
        (ime::OP_COMPOSE_REGION, None, 0, -1),
        (ime::OP_DELETE_SURROUNDING, None, -1, 0),
        (ime::OP_DELETE_SURROUNDING, None, 0, i32::MIN),
        (ime::OP_DELETE_SURROUNDING_CODE_POINTS, None, -1, 0),
        (ime::OP_SET_SELECTION, None, -1, 0),
        (ime::OP_SET_SELECTION, None, 0, -2),
        (ime::OP_ACTION, None, 99, 0),
        (ime::OP_ACTION, None, -1, 0),
        (ime::OP_MENU, None, 4, 0),
        (ime::OP_MENU, None, -1, 0),
        (ime::OP_COMPOSE, None, 1, 0),
    ];
    for (op, text, a, b) in calls {
        assert!(!host.ime_edit(op, text, a, b), "{op} {a} {b}");
    }
    assert!(!host.paste(&lone_high));
    assert!(!host.paste(&long));
    assert_eq!(
        (text_of(&mut host, buffer), host.editor_info()),
        before,
        "nothing changed"
    );
    assert_eq!(host.ime_text(ime::TEXT_BEFORE, -1), None);
    assert_eq!(host.ime_text(3, 1), None);

    // A commit's cursor may be negative: before the new text.
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&x), -1, 0));
    assert_eq!(text_of(&mut host, buffer), "axc");
    assert_eq!(host.editor_info().map(|i| [i[2], i[3]]), Some([0, 0]));
}

/// A request, its kind, its arguments and its text, as `ime::encode` gives them.
type EncodedRequest = (PlatformRequest, i32, [i64; 4], Option<String>);

/// The keyboard's requests for a field with `config`, each with its encoding.
fn keyboard_requests(config: InputConfig) -> Vec<EncodedRequest> {
    let selection = |start, end, composing| ImeSelection {
        start,
        end,
        composing,
    };
    vec![
        (
            PlatformRequest::StartInput {
                config,
                selection: selection(1, 3, Some((0, 2))),
                len_utf16: 5,
                focus_moved: true,
            },
            ime::REQUEST_START_INPUT,
            [1, 3, 0, 2],
            None,
        ),
        // A restart on the field that had the focus: Kotlin restarts input and leaves the
        // keyboard as the user left it.
        (
            PlatformRequest::StartInput {
                config,
                selection: selection(4, 4, None),
                len_utf16: 4,
                focus_moved: false,
            },
            ime::REQUEST_RESTART_INPUT,
            [4, 4, -1, -1],
            None,
        ),
        (
            PlatformRequest::SelectionChanged(selection(2, 2, None)),
            ime::REQUEST_SELECTION_CHANGED,
            [2, 2, -1, -1],
            None,
        ),
        (
            PlatformRequest::HideKeyboard,
            ime::REQUEST_HIDE_KEYBOARD,
            [0; 4],
            None,
        ),
        (
            PlatformRequest::ShowKeyboard,
            ime::REQUEST_SHOW_KEYBOARD,
            [0; 4],
            None,
        ),
        (PlatformRequest::Paste, ime::REQUEST_PASTE, [0; 4], None),
    ]
}

/// The clipboard's requests, each with its encoding.
fn clipboard_requests() -> Vec<EncodedRequest> {
    let some = |s: &str| Some(s.to_owned());
    vec![
        (
            PlatformRequest::Copy {
                text: "pw".into(),
                sensitive: true,
                serial: 7,
            },
            ime::REQUEST_COPY,
            [1, 7, 0, 0],
            some("pw"),
        ),
        (
            PlatformRequest::Copy {
                text: "hi".into(),
                sensitive: false,
                serial: 8,
            },
            ime::REQUEST_COPY,
            [0, 8, 0, 0],
            some("hi"),
        ),
        (
            PlatformRequest::ClearClipboard { serial: 7 },
            ime::REQUEST_CLEAR_CLIPBOARD,
            [0, 7, 0, 0],
            None,
        ),
    ]
}

#[test]
fn requests_encode_and_drain_in_order() {
    let config = InputConfig::new(InputKind::Text, EnterAction::Done, true, Capitalize::None);
    let some = |s: &str| Some(s.to_owned());
    for (r, kind, args, text) in keyboard_requests(config)
        .into_iter()
        .chain(clipboard_requests())
    {
        assert_eq!(ime::encode(r, DENSITY), Request { kind, args, text });
    }

    let (mut host, _probe, _) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("hi")), 1, 0));
    // Taken one at a time, later requests queue behind the ones still waiting.
    assert_eq!(
        drain_one(&mut host),
        Some(request_of(ime::REQUEST_START_INPUT, [0, 0, -1, -1], None))
    );
    assert!(host.ime_edit(ime::OP_MENU, None, ime::MENU_SELECT_ALL, 0));
    assert!(host.ime_edit(ime::OP_MENU, None, ime::MENU_COPY, 0));
    assert!(host.ime_edit(ime::OP_MENU, None, ime::MENU_PASTE, 0));
    assert_eq!(
        drain(&mut host),
        [
            request_of(ime::REQUEST_SELECTION_CHANGED, [2, 2, -1, -1], None),
            request_of(ime::REQUEST_SELECTION_CHANGED, [0, 2, -1, -1], None),
            request_of(ime::REQUEST_COPY, [0, 1, 0, 0], some("hi")),
            request_of(ime::REQUEST_PASTE, [0; 4], None),
        ]
    );
    assert!(host.take_request().is_none(), "drained");
}

fn drain_one(host: &mut Host) -> Option<ime::Request> {
    host.take_request()
}

/// A hardware keyboard's dead key and the character it becomes are typed into a password
/// field. The host makes no `String` of its own for either: the text the keyboard call needs
/// is the only heap copy, and the core wipes it. Counted exactly (rule 11): the held accent's
/// call, and the commit that follows it, which had made a second copy of the character
/// (one `String`, two heap operations) before the host encoded it into a stack buffer. 97 and
/// 96 before effect and memo reruns kept their lists' room (2026-12-17).
#[test]
fn a_dead_key_composes_without_a_heap_copy() {
    let (mut host, _probe, buffer) = focused_field(true);
    let held = heap::ops_here(|| {
        press_acute(&mut host);
    });
    let composed = heap::ops_here(|| {
        host.key(KEYCODE_E, 0, 'e' as i32, false, false);
    });
    assert_eq!(text_of(&mut host, buffer), "é");
    assert_eq!(
        (held, composed),
        (27, 26),
        "heap operations of the two calls"
    );
}
