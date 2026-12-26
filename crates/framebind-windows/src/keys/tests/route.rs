//! The route of a key: the text service first, then the app, then Windows.

use framebind_core::{Key, KeyEvent, Modifiers};

use super::super::route::*;
use super::{ALT, ALT_GR, CTRL, NONE};
use crate::messages::character::{WM_CHAR, WM_DEADCHAR, WM_SYSCHAR, half_wipes};
use crate::messages::key::{KeyMessage, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, key};

const BACKSPACE: usize = 0x08;
const LETTER_Q: usize = 0x51;

fn message(msg: u32, virtual_key: usize) -> KeyMessage {
    key(msg, virtual_key, 1).expect("a key message")
}

/// A press of `virtual_key` that no text service took.
fn press(route: &mut KeyRoute, virtual_key: usize, mods: Modifiers) -> KeyStep {
    route.step(message(WM_KEYDOWN, virtual_key), mods, None, false)
}

/// A character message of `unit` with no field focused.
fn typed(route: &mut KeyRoute, msg: u32, unit: usize, mods: Modifiers) -> Option<KeyStep> {
    route.character(msg, unit, 1, mods)
}

fn char_event(character: char, mods: Modifiers) -> Option<KeyStep> {
    Some(KeyStep::App(KeyEvent::new(Key::Char(character), mods)))
}

#[test]
fn a_key_a_text_service_took_stops() {
    let mut route = KeyRoute::new();
    let pressed = route.step(message(WM_KEYDOWN, BACKSPACE), NONE, None, true);
    assert_eq!(pressed, KeyStep::Stop);
    assert_eq!(
        typed(&mut route, WM_CHAR, 0x61, NONE),
        Some(KeyStep::Stop),
        "a character Windows made of it is not typed"
    );
    let released = route.step(message(WM_KEYUP, BACKSPACE), NONE, None, true);
    assert_eq!(released, KeyStep::Stop);
}

#[test]
fn a_named_key_goes_to_the_app() {
    let mut route = KeyRoute::new();
    assert_eq!(
        press(&mut route, BACKSPACE, NONE),
        KeyStep::App(KeyEvent::new(Key::Backspace, NONE))
    );
    let held = key(WM_KEYDOWN, BACKSPACE, 1 | 1 << 30).expect("a key message");
    assert_eq!(
        route.step(held, NONE, None, false),
        KeyStep::App(KeyEvent::new(Key::Backspace, NONE).with_repeat(true))
    );
}

#[test]
fn the_character_of_a_taken_key_drops() {
    let mut route = KeyRoute::new();
    press(&mut route, BACKSPACE, NONE);
    let character = typed(&mut route, WM_CHAR, 0x61, NONE);
    assert_eq!(character, char_event('a', NONE), "the app has not taken it");
    route.taken();
    for msg in [WM_CHAR, WM_SYSCHAR, WM_DEADCHAR] {
        assert_eq!(typed(&mut route, msg, 0x61, NONE), Some(KeyStep::Stop));
    }
}

#[test]
fn the_next_key_types_again() {
    let mut route = KeyRoute::new();
    press(&mut route, 0x41, CTRL);
    route.taken();
    assert_eq!(press(&mut route, LETTER_Q, NONE), KeyStep::PassOn);
    let character = typed(&mut route, WM_CHAR, 0x71, NONE);
    assert_eq!(character, char_event('q', NONE));
}

#[test]
fn a_release_ends_the_drop() {
    // A character with no key of its own (the emoji panel's) may follow.
    let mut route = KeyRoute::new();
    press(&mut route, 0x41, CTRL);
    route.taken();
    let step = route.step(message(WM_KEYUP, 0x41), CTRL, None, false);
    assert_eq!(step, KeyStep::PassOn);
    let character = typed(&mut route, WM_CHAR, 0x61, NONE);
    assert_eq!(character, char_event('a', NONE));
}

#[test]
fn a_system_key_passes_on_untaken() {
    let mut route = KeyRoute::new();
    // Alt+Q comes as a character next, and a lone Alt is the system's.
    for virtual_key in [LETTER_Q, 0x12] {
        let step = route.step(message(WM_SYSKEYDOWN, virtual_key), ALT, None, false);
        assert_eq!(step, KeyStep::PassOn);
    }
    // Alt+Left and Alt+F4 are the app's to take first; one it does not take is passed on, and
    // Windows closes the window.
    for (virtual_key, named) in [(0x25, Key::Left), (0x73, Key::F(4))] {
        assert_eq!(
            route.step(message(WM_SYSKEYDOWN, virtual_key), ALT, None, false),
            KeyStep::App(KeyEvent::new(named, ALT))
        );
    }
    let released = route.step(message(WM_SYSKEYUP, 0x12), NONE, None, false);
    assert_eq!(released, KeyStep::PassOn);
}

#[test]
fn losing_the_focus_forgets_the_taken_key() {
    let mut route = KeyRoute::new();
    press(&mut route, BACKSPACE, NONE);
    route.taken();
    route.clear();
    let character = typed(&mut route, WM_CHAR, 0x61, NONE);
    assert_eq!(character, char_event('a', NONE));
}

#[test]
fn an_alt_shortcut_reaches_the_app() {
    let mut route = KeyRoute::new();
    route.step(message(WM_SYSKEYDOWN, LETTER_Q), ALT, None, false);
    let shortcut = typed(&mut route, WM_SYSCHAR, 0x71, ALT);
    assert_eq!(shortcut, char_event('q', ALT));
}

#[test]
fn an_alt_character_goes_to_the_app_first() {
    let mut route = KeyRoute::new();
    // Alt+Q, and Alt+Space, the window menu's: the app's field keys leave them to Windows.
    for (unit, character) in [(0x71, 'q'), (0x20, ' ')] {
        let step = route.character(WM_SYSCHAR, unit, 1, ALT);
        assert_eq!(step, char_event(character, ALT));
    }
    let text = route.character(WM_CHAR, 0x71, 1, NONE);
    assert_eq!(text, char_event('q', NONE));
}

#[test]
fn an_alt_gr_character_is_text() {
    let mut route = KeyRoute::new();
    // AltGr+Q on a German layout.
    let step = route.step(message(WM_KEYDOWN, LETTER_Q), ALT_GR, Some('q'), false);
    assert_eq!(step, KeyStep::PassOn);
    let text = route.character(WM_CHAR, 0x40, 1, ALT_GR);
    assert_eq!(text, char_event('@', NONE));
}

#[test]
fn a_control_character_key_is_heard_once() {
    // Windows makes a space of Ctrl+Space too, whether or not the app took the key.
    let mut route = KeyRoute::new();
    let step = route.step(message(WM_KEYDOWN, 0x20), CTRL, Some(' '), false);
    assert_eq!(Some(step), char_event(' ', CTRL));
    assert_eq!(typed(&mut route, WM_CHAR, 0x20, CTRL), Some(KeyStep::Stop));
}

#[test]
fn a_dead_key_is_windows_own() {
    let mut route = KeyRoute::new();
    for msg in [WM_DEADCHAR, WM_KEYDOWN] {
        assert_eq!(typed(&mut route, msg, 0x60, NONE), None);
    }
}

#[test]
fn a_dropped_character_wipes_the_half() {
    let (high, low) = (0xD83D, 0xDE00);
    let wipes = |act: fn(&mut KeyRoute)| {
        let mut route = KeyRoute::new();
        assert_eq!(typed(&mut route, WM_CHAR, high, NONE), Some(KeyStep::Stop));
        let before = half_wipes();
        act(&mut route);
        assert_eq!(half_wipes() - before, 1);
        // The other half is alone now.
        let alone = route.character(WM_CHAR, low, 1, NONE);
        assert!(matches!(alone, Some(KeyStep::PassOn | KeyStep::Stop)));
    };
    wipes(|route| {
        route.taken();
        assert_eq!(typed(route, WM_CHAR, 0x61, NONE), Some(KeyStep::Stop));
    });
    wipes(KeyRoute::field_changed);
    wipes(KeyRoute::clear);
}

#[test]
fn a_route_prints_no_character() {
    let step = press(&mut KeyRoute::new(), LETTER_Q, CTRL);
    let shown = format!("{step:?}");
    assert!(shown.contains("Char(_)"), "{shown}");
    assert!(!shown.contains('q') && !shown.contains("81"), "{shown}");
}
