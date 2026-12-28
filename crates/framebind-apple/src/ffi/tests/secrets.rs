//! What the exports, the log and `Debug` give away of a password on the gallery's Fields page.
//! `tests/secrets.rs` watches the freed blocks, which needs an allocator of its own.

use accesskit::{Role, Toggled};
use framebind_core::{ImeSelection, PlatformRequest};

use super::input::{
    commit, info, of_kind, password_focused, send, take_all, take_all_keeping_copy,
};
use super::queries::{BULLET, fields, rect_of, text_of};
use super::*;
use crate::codes::{
    EDIT_COMMIT, EDIT_COMPOSE, EDIT_MENU, KEY_CHARACTER, KEYBOARD_ASCII, MENU_COPY, MENU_CUT,
    MENU_SELECT_ALL, REQUEST_COPY,
};
use crate::ime::{self, WireEditorInfo, WireRect, WireRequest};
use crate::keys::{FieldState, key_action};
use crate::test_support::{SECRET_FLAGS, secret_config, utf16};

/// Its length of 29 is no other number in the session's log lines.
const MARKER: &str = "Fb8-secret-marker-pass-QzW!#7";

const _: () = assert!(MARKER.is_ascii());

const MARKER_UNITS: usize = MARKER.len();

const MARKER_END: i64 = MARKER_UNITS as i64;

fn eye_shows(host: i64) -> bool {
    let tree = host_of(host)
        .expect("a live host")
        .core_mut()
        .app_mut()
        .accessibility_tree();
    let eye = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Button && node.label() == Some("Show password"))
        .map(|(_, node)| node.toggled())
        .expect("the password's eye");
    eye == Some(Toggled::True)
}

pub(super) fn password_with(text: &str, reveal: bool) -> (i64, Clock) {
    let (host, mut clock) = password_focused();
    if !text.is_empty() {
        assert!(commit(host, text));
    }
    settle(host, &mut clock);
    if reveal {
        click(host, &mut clock, "Show password");
        settle(host, &mut clock);
        assert!(eye_shows(host), "the eye shows the text");
    }
    (host, clock)
}

/// The last one ends past the text.
const RANGES: [(i64, i64); 7] = [
    (0, 0),
    (0, 1),
    (1, 1),
    (1, 3),
    (2, 4),
    (0, MARKER_END),
    (0, 64),
];

#[test]
fn a_secret_answers_only_bullets() {
    let (host, mut clock) = password_with(MARKER, false);
    for reveal in [false, true] {
        if reveal {
            click(host, &mut clock, "Show password");
            settle(host, &mut clock);
            assert!(eye_shows(host), "the eye shows the text");
        }
        let held = info(host).expect("the password has the focus");
        assert_eq!(
            held.flags & SECRET_FLAGS,
            SECRET_FLAGS,
            "revealed: {reveal}"
        );
        assert_eq!(held.keyboard, KEYBOARD_ASCII, "revealed: {reveal}");
        for (start, end) in RANGES {
            let answer = text_of(host, start, end, 64).expect("a focused field answers");
            assert!(answer.chars().all(|c| c == BULLET), "revealed: {reveal}");
            let units = usize::try_from(end.min(MARKER_END) - start).expect("an ordered range");
            assert_eq!(answer.chars().count(), units, "a bullet per unit");
        }
        if !reveal {
            assert!(send(host, EDIT_MENU, "", i64::from(MENU_SELECT_ALL), 0));
            send(host, EDIT_MENU, "", i64::from(MENU_COPY), 0);
            send(host, EDIT_MENU, "", i64::from(MENU_CUT), 0);
            settle(host, &mut clock);
            let copies = of_kind(&take_all_keeping_copy(host), REQUEST_COPY);
            assert!(copies.is_empty(), "a masked password queues no copy");
            let mut units = [0_u16; 64];
            // SAFETY: `units` is live for the call, with the capacity given.
            let written =
                unsafe { framebind_host_request_text(host, units.as_mut_ptr(), units.len()) };
            assert_eq!(written, -1, "no copy is held");
            assert_eq!(password_units(host), MARKER_END, "nothing was cut");
        }
    }
    framebind_host_destroy(host);
}

fn password_units(host: i64) -> i64 {
    info(host).expect("the password has the focus").len_utf16
}

/// Every box for [`RANGES`], the offsets at points over the window, and the selection's end.
fn secret_answers(text: &str) -> (Vec<[f32; 4]>, Vec<i64>, i64) {
    let (host, _clock) = password_with(text, true);
    let rects: Vec<[f32; 4]> = RANGES
        .iter()
        .map(|&(start, end)| fields(&rect_of(host, start, end).expect("a secret answers its row")))
        .collect();
    let [_, y, _, h] = rects[0];
    let points = [
        (0.0, y),
        (40.0, y + h / 2.0),
        (500.0, y + h),
        (779.0, 0.0),
        (5.0, 1600.0),
    ];
    let offsets = points
        .iter()
        .map(|&(x, y)| framebind_host_ime_offset_at(host, x, y))
        .collect();
    let end = info(host)
        .expect("the password has the focus")
        .selection_end;
    framebind_host_destroy(host);
    (rects, offsets, end)
}

#[test]
fn secret_geometry_ignores_the_text() {
    // Narrow and wide glyphs.
    let texts = ["iiii", "WWWW", "ii", "WWWWWWWWWWWW"];
    let answers: Vec<_> = texts.iter().map(|text| secret_answers(text)).collect();
    let first = answers[0].0[0];
    assert_eq!((first[0], first[2]), (0.0, 0.0), "no x and no width");
    assert!(first[3] > 0.0, "the row has a height");
    for ((rects, offsets, end), text) in answers.iter().zip(texts) {
        assert_eq!(
            *end,
            i64::try_from(text.len()).expect("short"),
            "the caret ends it"
        );
        for rect in rects {
            assert_eq!(*rect, first, "every range of {} units", text.len());
        }
        for offset in offsets {
            assert_eq!(offset, end, "every point answers the selection's end");
        }
    }
}

/// The lines of a session that types the marker, reveals it, copies it, cuts it and goes to the
/// background and back. With `handed` the copy is handed over as on an iPhone.
fn password_session_lines(typing: bool, handed: bool) -> Vec<String> {
    take_lines();
    let (host, mut clock) = password_with(if typing { MARKER } else { "" }, true);
    if handed {
        host_of(host).expect("a live host").pretend_iphone(true);
    }
    assert!(send(host, EDIT_MENU, "", i64::from(MENU_SELECT_ALL), 0));
    send(host, EDIT_MENU, "", i64::from(MENU_COPY), 0);
    settle(host, &mut clock);
    let copies = of_kind(&take_all_keeping_copy(host), REQUEST_COPY);
    if typing {
        // Refused everywhere but on an iPhone.
        assert_eq!(
            copies.len(),
            usize::from(handed),
            "copied when handed over only"
        );
        let mut units = [0_u16; 64];
        // SAFETY: `units` is live for the call, with the capacity given.
        let written = unsafe { framebind_host_request_text(host, units.as_mut_ptr(), 64) };
        let expected = if handed { MARKER_END } else { -1 };
        assert_eq!(
            written, expected,
            "the copy's text is handed over once, or never"
        );
    }
    send(host, EDIT_MENU, "", i64::from(MENU_CUT), 0);
    settle(host, &mut clock);
    take_all(host);
    framebind_host_foreground(host, false);
    framebind_host_foreground(host, true);
    settle(host, &mut clock);
    framebind_host_destroy(host);
    take_lines().into_iter().map(|(_, line)| line).collect()
}

fn length_tokens(line: &str) -> Vec<&str> {
    line.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|token| {
            token
                .split_once('=')
                .is_some_and(|(_, v)| v.parse() == Ok(MARKER_UNITS))
        })
        .collect()
}

#[test]
fn no_log_line_holds_the_password() {
    // With nothing typed there is no such token, so a hit below comes from the password.
    let quiet = password_session_lines(false, true);
    for line in &quiet {
        assert!(
            length_tokens(line).is_empty(),
            "a line without typing: {line}"
        );
    }
    for handed in [true, false] {
        let lines = password_session_lines(true, handed);
        assert!(!lines.is_empty(), "the session logs its fixed lines");
        for line in &lines {
            assert!(
                !line.contains("marker") && !line.contains("QzW"),
                "handed over: {handed}: {line}"
            );
            assert!(
                length_tokens(line).is_empty(),
                "a line holds the typed length: {line}"
            );
        }
    }
}

/// Whether `T` has a `Debug`. The inherent constant exists only with the bound, and is found before
/// the trait's default.
struct Probe<T: ?Sized>(std::marker::PhantomData<T>);

trait NoDebug {
    const HAS_DEBUG: bool = false;
}

impl<T: ?Sized> NoDebug for Probe<T> {}

impl<T: ?Sized + std::fmt::Debug> Probe<T> {
    const HAS_DEBUG: bool = true;
}

fn hides_marker(shown: &str) {
    assert!(
        !shown.contains("marker") && !shown.contains("QzW"),
        "{shown}"
    );
    assert!(!shown.contains(&MARKER_UNITS.to_string()), "{shown}");
}

#[test]
fn debug_of_every_new_type_hides_text() {
    let units = utf16(MARKER);
    let mut last = None;
    // Sensitive: no text and no length.
    let copy = PlatformRequest::Copy {
        text: MARKER.to_owned(),
        sensitive: true,
        serial: 1,
    };
    hides_marker(&format!(
        "{:?}",
        ime::encode(copy, &mut last, None).expect("encoded")
    ));
    // Not sensitive: the length may show.
    let plain = PlatformRequest::Copy {
        text: MARKER.to_owned(),
        sensitive: false,
        serial: 2,
    };
    let shown = format!(
        "{:?}",
        ime::encode(plain, &mut last, None).expect("encoded")
    );
    assert!(
        !shown.contains("marker") && !shown.contains("QzW"),
        "{shown}"
    );
    let selection = ImeSelection::new(MARKER_UNITS, MARKER_UNITS, None);
    let start = PlatformRequest::StartInput {
        config: secret_config(true),
        selection,
        len_utf16: MARKER_UNITS,
        focus_moved: true,
    };
    hides_marker(&format!(
        "{:?}",
        ime::encode(start, &mut last, None).expect("encoded")
    ));
    let moved = PlatformRequest::SelectionChanged(selection);
    let config = secret_config(false);
    let encoded = ime::encode(moved, &mut last, Some(&config)).expect("encoded");
    hides_marker(&format!("{encoded:?}"));
    for op in [EDIT_COMMIT, EDIT_COMPOSE] {
        let edit = ime::edit(op, Some(&units), 1, 0).expect("a valid edit");
        hides_marker(&format!("{edit:?}"));
    }
    let action = key_action(
        KEY_CHARACTER,
        u32::from('Q'),
        0,
        false,
        false,
        FieldState::FocusedBare,
    )
    .expect("a character");
    let shown = format!("{action:?}");
    assert!(!shown.contains('Q'), "{shown}");
    // The last one has a `Debug`, which proves that the probe finds one.
    let printed = [
        Probe::<AppleHost>::HAS_DEBUG,
        Probe::<WireRequest>::HAS_DEBUG,
        Probe::<WireEditorInfo>::HAS_DEBUG,
        Probe::<WireRect>::HAS_DEBUG,
        Probe::<ImeSelection>::HAS_DEBUG,
    ];
    assert_eq!(
        printed,
        [false, false, false, false, true],
        "AppleHost, WireRequest, WireEditorInfo and WireRect print nothing"
    );
}

#[test]
fn background_masks_a_revealed_password() {
    let (host, mut clock) = password_with(MARKER, true);
    framebind_host_foreground(host, false);
    framebind_host_foreground(host, true);
    settle(host, &mut clock);
    assert!(!eye_shows(host), "the eye reads masked again");
    let held = info(host).expect("the password keeps the focus");
    assert_eq!(
        held.flags & SECRET_FLAGS,
        SECRET_FLAGS,
        "a reveal never cleared them"
    );
    let bullets = text_of(host, 0, MARKER_END, MARKER_UNITS).expect("a focused field answers");
    assert!(bullets.chars().all(|c| c == BULLET));
    framebind_host_destroy(host);
}
