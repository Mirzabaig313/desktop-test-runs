//! The request and back codes and the request slots, against the list both sides share:
//! `android/host/src/test/resources/request-and-back-codes.txt`, which the Kotlin test
//! `RequestAndBackCodesTest` reads against `HostActivity`'s constants.

use std::collections::BTreeMap;

use crate::ime::*;
use framebind_core::{
    AutofillId, Capitalize, EnterAction, FlingAxis, FlingId, Haptic, ImeSelection, InputConfig,
    InputKind, PlatformRequest,
};
use framebind_host::host::{BACK_CANCELLED, BACK_INVOKED, BACK_PROGRESS, BACK_STARTED, EDGE_NONE};

const SHARED_LIST: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../android/host/src/test/resources/request-and-back-codes.txt"
));

/// The shared list as name and value. Fails on a line that is not `NAME = <whole number>` and
/// on a name written twice.
fn shared_list() -> BTreeMap<&'static str, i64> {
    let mut codes = BTreeMap::new();
    for line in SHARED_LIST.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line
            .split_once(" = ")
            .unwrap_or_else(|| panic!("{line:?} is not `NAME = value`"));
        let value: i64 = value
            .parse()
            .unwrap_or_else(|_| panic!("{line:?}'s value is not a whole number"));
        assert!(
            codes.insert(name, value).is_none(),
            "{name} is listed twice"
        );
    }
    codes
}

/// Every Rust constant the shared list names, with its value.
fn rust_codes() -> BTreeMap<&'static str, i64> {
    let slot = |s: usize| i64::try_from(s).expect("a small slot");
    BTreeMap::from([
        ("REQUEST_ARRAY_LENGTH", slot(REQUEST_ARRAY_LENGTH)),
        ("REQUEST_NONE", REQUEST_NONE.into()),
        ("REQUEST_START_INPUT", REQUEST_START_INPUT.into()),
        ("REQUEST_HIDE_KEYBOARD", REQUEST_HIDE_KEYBOARD.into()),
        (
            "REQUEST_SELECTION_CHANGED",
            REQUEST_SELECTION_CHANGED.into(),
        ),
        ("REQUEST_COPY", REQUEST_COPY.into()),
        ("REQUEST_CLEAR_CLIPBOARD", REQUEST_CLEAR_CLIPBOARD.into()),
        ("REQUEST_PASTE", REQUEST_PASTE.into()),
        ("REQUEST_SHOW_KEYBOARD", REQUEST_SHOW_KEYBOARD.into()),
        ("REQUEST_FLING_START", REQUEST_FLING_START.into()),
        ("REQUEST_FLING_STOP", REQUEST_FLING_STOP.into()),
        ("REQUEST_RESTART_INPUT", REQUEST_RESTART_INPUT.into()),
        ("REQUEST_OPEN_URL", REQUEST_OPEN_URL.into()),
        ("REQUEST_SHARE_TEXT", REQUEST_SHARE_TEXT.into()),
        ("REQUEST_HAPTIC", REQUEST_HAPTIC.into()),
        (
            "REQUEST_OPEN_APP_SETTINGS",
            REQUEST_OPEN_APP_SETTINGS.into(),
        ),
        ("REQUEST_AUTOFILL_ENTER", REQUEST_AUTOFILL_ENTER.into()),
        ("REQUEST_AUTOFILL_EXIT", REQUEST_AUTOFILL_EXIT.into()),
        ("REQUEST_AUTOFILL_CANCEL", REQUEST_AUTOFILL_CANCEL.into()),
        ("SLOT_SELECTION_START", slot(SLOT_SELECTION_START)),
        ("SLOT_SELECTION_END", slot(SLOT_SELECTION_END)),
        ("SLOT_COMPOSING_START", slot(SLOT_COMPOSING_START)),
        ("SLOT_COMPOSING_END", slot(SLOT_COMPOSING_END)),
        ("SLOT_COPY_SENSITIVE", slot(SLOT_COPY_SENSITIVE)),
        ("SLOT_COPY_SERIAL", slot(SLOT_COPY_SERIAL)),
        (
            "SLOT_CLEAR_CLIPBOARD_SERIAL",
            slot(SLOT_CLEAR_CLIPBOARD_SERIAL),
        ),
        ("SLOT_FLING_ID", slot(SLOT_FLING_ID)),
        ("SLOT_FLING_SPEED_PX", slot(SLOT_FLING_SPEED_PX)),
        ("SLOT_FLING_AXIS", slot(SLOT_FLING_AXIS)),
        ("SLOT_FLING_UP_NS", slot(SLOT_FLING_UP_NS)),
        ("SLOT_HAPTIC_KIND", slot(SLOT_HAPTIC_KIND)),
        ("SLOT_AUTOFILL_ID", slot(SLOT_AUTOFILL_ID)),
        ("HAPTIC_TAP", HAPTIC_TAP),
        ("HAPTIC_LONG_PRESS", HAPTIC_LONG_PRESS),
        ("HAPTIC_SELECTION", HAPTIC_SELECTION),
        ("HAPTIC_TOGGLE_ON", HAPTIC_TOGGLE_ON),
        ("HAPTIC_TOGGLE_OFF", HAPTIC_TOGGLE_OFF),
        ("HAPTIC_CONFIRM", HAPTIC_CONFIRM),
        ("HAPTIC_REJECT", HAPTIC_REJECT),
        ("HAPTIC_THRESHOLD", HAPTIC_THRESHOLD),
        ("BACK_STARTED", BACK_STARTED.into()),
        ("BACK_PROGRESS", BACK_PROGRESS.into()),
        ("BACK_CANCELLED", BACK_CANCELLED.into()),
        ("BACK_INVOKED", BACK_INVOKED.into()),
        ("EDGE_NONE", EDGE_NONE.into()),
    ])
}

#[test]
fn the_rust_codes_equal_the_shared_list() {
    let (shared, rust) = (shared_list(), rust_codes());
    for (name, value) in &shared {
        assert_eq!(
            rust.get(name),
            Some(value),
            "Rust's {name} against the shared list"
        );
    }
    for name in rust.keys() {
        assert!(
            shared.contains_key(name),
            "{name} is not in the shared list"
        );
    }
}

/// The numbers `nativeTakeRequest` writes for `r`.
fn numbers(r: PlatformRequest) -> [i64; REQUEST_ARRAY_LENGTH] {
    encode(r, 1.0).numbers()
}

/// The array a request of `kind` with `slots` holds: each value in its named slot, 0 in the
/// others.
fn expected(kind: i32, slots: &[(usize, i64)]) -> [i64; REQUEST_ARRAY_LENGTH] {
    let mut want = [0; REQUEST_ARRAY_LENGTH];
    want[0] = kind.into();
    for &(slot, value) in slots {
        want[slot] = value;
    }
    want
}

/// Each number sits in the slot its name gives, and the slots a kind does not use hold 0: the
/// slots are what Kotlin reads by name.
#[test]
fn each_request_number_sits_in_its_named_slot() {
    let selection = ImeSelection {
        start: 11,
        end: 12,
        composing: Some((13, 14)),
    };
    let selected = [
        (SLOT_SELECTION_START, 11),
        (SLOT_SELECTION_END, 12),
        (SLOT_COMPOSING_START, 13),
        (SLOT_COMPOSING_END, 14),
    ];
    let config = InputConfig::new(InputKind::Text, EnterAction::Done, true, Capitalize::None);
    for focus_moved in [true, false] {
        let start = PlatformRequest::StartInput {
            config,
            selection,
            len_utf16: 20,
            focus_moved,
        };
        let kind = if focus_moved {
            REQUEST_START_INPUT
        } else {
            REQUEST_RESTART_INPUT
        };
        assert_eq!(numbers(start), expected(kind, &selected));
    }
    assert_eq!(
        numbers(PlatformRequest::SelectionChanged(selection)),
        expected(REQUEST_SELECTION_CHANGED, &selected)
    );
    for (r, kind) in [
        (PlatformRequest::HideKeyboard, REQUEST_HIDE_KEYBOARD),
        (PlatformRequest::ShowKeyboard, REQUEST_SHOW_KEYBOARD),
        (PlatformRequest::Paste, REQUEST_PASTE),
    ] {
        assert_eq!(numbers(r), expected(kind, &[]));
    }

    let copy = PlatformRequest::Copy {
        text: "x".into(),
        sensitive: true,
        serial: 21,
    };
    assert_eq!(
        numbers(copy),
        expected(
            REQUEST_COPY,
            &[(SLOT_COPY_SENSITIVE, 1), (SLOT_COPY_SERIAL, 21)]
        )
    );
    assert_eq!(
        numbers(PlatformRequest::ClearClipboard { serial: 22 }),
        expected(
            REQUEST_CLEAR_CLIPBOARD,
            &[(SLOT_CLEAR_CLIPBOARD_SERIAL, 22)]
        )
    );

    let id = FlingId::new(31).expect("an id");
    let mut fling = encode(
        PlatformRequest::FlingStart {
            id,
            speed: 32.0,
            axis: FlingAxis::Horizontal,
        },
        1.0,
    );
    let flung = [
        (SLOT_FLING_ID, 31),
        (SLOT_FLING_SPEED_PX, 32),
        (SLOT_FLING_AXIS, FLING_AXIS_HORIZONTAL),
    ];
    assert_eq!(fling.numbers(), expected(REQUEST_FLING_START, &flung));
    fling.set_number(SLOT_FLING_UP_NS, 33);
    let mut with_up = flung.to_vec();
    with_up.push((SLOT_FLING_UP_NS, 33));
    assert_eq!(fling.numbers(), expected(REQUEST_FLING_START, &with_up));
    assert_eq!(
        numbers(PlatformRequest::FlingStop { id }),
        expected(REQUEST_FLING_STOP, &[(SLOT_FLING_ID, 31)])
    );
}

/// The four host actions: each kind has its code, a haptic its kind's number in its slot, and
/// no other number is set.
#[test]
fn host_actions_encode_with_their_codes() {
    let url = PlatformRequest::OpenUrl {
        url: "https://example.org".into(),
    };
    assert_eq!(numbers(url), expected(REQUEST_OPEN_URL, &[]));
    let share = PlatformRequest::ShareText { text: "x".into() };
    assert_eq!(numbers(share), expected(REQUEST_SHARE_TEXT, &[]));
    assert_eq!(
        numbers(PlatformRequest::OpenAppSettings),
        expected(REQUEST_OPEN_APP_SETTINGS, &[])
    );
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
    for (i, (kind, number)) in kinds.into_iter().enumerate() {
        assert_eq!(
            number,
            i64::try_from(i).expect("small"),
            "{kind:?}: 0 to 7 in order"
        );
        assert_eq!(
            numbers(PlatformRequest::Haptic(kind)),
            expected(REQUEST_HAPTIC, &[(SLOT_HAPTIC_KIND, number)]),
            "{kind:?}"
        );
    }
}

/// A link's and a share's text go to Kotlin with the request; the others carry none.
#[test]
fn a_link_and_a_share_carry_their_text() {
    let url = encode(
        PlatformRequest::OpenUrl {
            url: "mailto:a@example.org".into(),
        },
        1.0,
    );
    assert_eq!(url.text.as_deref(), Some("mailto:a@example.org"));
    let share = encode(PlatformRequest::ShareText { text: "hi".into() }, 1.0);
    assert_eq!(share.text.as_deref(), Some("hi"));
    assert_eq!(encode(PlatformRequest::OpenAppSettings, 1.0).text, None);
    assert_eq!(encode(PlatformRequest::Haptic(Haptic::Tap), 1.0).text, None);
}

/// The requests for Android's autofill carry the field's id, and the cancel nothing.
#[test]
fn autofill_requests_carry_the_id_alone() {
    let id = AutofillId::new(41).expect("positive");
    for kind in [REQUEST_AUTOFILL_ENTER, REQUEST_AUTOFILL_EXIT] {
        let request = autofill_request(kind, Some(id));
        assert_eq!(request.numbers(), expected(kind, &[(SLOT_AUTOFILL_ID, 41)]));
        assert_eq!(request.text, None);
    }
    assert_eq!(
        autofill_request(REQUEST_AUTOFILL_CANCEL, None).numbers(),
        expected(REQUEST_AUTOFILL_CANCEL, &[])
    );
}

/// The Rust sources that hold the shared codes, for the completeness check.
const REQUEST_RS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/ime/request.rs"));
const HOST_CORE_RS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../framebind-host/src/host/mod.rs"
));

/// The names of `const`s in `source` that start with one of `prefixes`, any visibility.
fn constants_named(source: &'static str, prefixes: &[&str]) -> Vec<&'static str> {
    source
        .lines()
        .map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix("pub(crate) ").unwrap_or(line);
            line.strip_prefix("pub ").unwrap_or(line)
        })
        .filter_map(|line| line.strip_prefix("const "))
        .filter_map(|rest| rest.split_once(':'))
        .map(|(name, _)| name)
        .filter(|name| prefixes.iter().any(|p| name.starts_with(p)))
        .collect()
}

/// A code added to `request.rs` or `framebind-host/src/host/mod.rs` without the shared list fails here, so a code
/// cannot cross JNI unchecked.
#[test]
fn every_request_slot_and_back_code_is_in_the_shared_list() {
    let shared = shared_list();
    let found: Vec<&str> = constants_named(REQUEST_RS, &["REQUEST_", "SLOT_", "HAPTIC_"])
        .into_iter()
        .chain(constants_named(HOST_CORE_RS, &["BACK_", "EDGE_NONE"]))
        .collect();
    assert_eq!(
        found.len(),
        rust_codes().len(),
        "the codes found: {found:?}"
    );
    for name in found {
        assert!(
            shared.contains_key(name),
            "{name} is not in the shared list"
        );
    }
}
