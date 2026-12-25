//! The key rule alone: the table of what a key press becomes and the route while a field has the
//! focus or composes. The exports' own tests are in `ffi/tests/keys.rs`.

use framebind_core::{Key, KeyEvent, Modifiers};

use super::{FieldState, KeyAction, key_action, state_for_menu};
use crate::codes::{
    KEY_BACKSPACE, KEY_CHARACTER, KEY_CONTEXT_MENU, KEY_DELETE, KEY_DOWN, KEY_END, KEY_ENTER,
    KEY_ESCAPE, KEY_HOME, KEY_LEFT, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT, KEY_TAB, KEY_UP,
    MOD_COMMAND, MOD_CONTROL, MOD_OPTION, MOD_SHIFT,
};

/// Every key code the header names, in order.
const ALL_KEYS: [i32; 15] = [
    KEY_CHARACTER,
    KEY_BACKSPACE,
    KEY_DELETE,
    KEY_ENTER,
    KEY_TAB,
    KEY_ESCAPE,
    KEY_LEFT,
    KEY_RIGHT,
    KEY_UP,
    KEY_DOWN,
    KEY_HOME,
    KEY_END,
    KEY_CONTEXT_MENU,
    KEY_PAGE_UP,
    KEY_PAGE_DOWN,
];

const NO_MODS: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

fn ctrl() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..NO_MODS
    }
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..NO_MODS
    }
}

fn app(key: Key, mods: Modifiers) -> Option<KeyAction> {
    Some(KeyAction::App(KeyEvent::new(key, mods)))
}

/// A hardware, non-repeat press of a key with no character.
fn press(key: i32, modifiers: i32, field: FieldState) -> Option<KeyAction> {
    key_action(key, 0, modifiers, false, false, field)
}

/// A hardware, non-repeat press of a character key.
fn typed(character: char, modifiers: i32, field: FieldState) -> Option<KeyAction> {
    key_action(
        KEY_CHARACTER,
        u32::from(character),
        modifiers,
        false,
        false,
        field,
    )
}

#[test]
fn command_letters_are_menu_shortcuts() {
    for letter in ['a', 'c', 'x', 'v'] {
        assert_eq!(
            typed(letter, MOD_COMMAND, FieldState::None),
            app(Key::Char(letter), ctrl()),
            "Command {letter} is Ctrl {letter}"
        );
    }
    assert_eq!(
        typed('C', MOD_COMMAND, FieldState::None),
        app(Key::Char('c'), ctrl()),
        "the letter's case does not matter"
    );
    for other in ['z', 'q', 'w', 'f'] {
        assert_eq!(
            typed(other, MOD_COMMAND, FieldState::None),
            Some(KeyAction::PassOn),
            "Command {other} is the system's"
        );
    }
    assert_eq!(
        typed('c', MOD_COMMAND | MOD_SHIFT, FieldState::None),
        Some(KeyAction::PassOn),
        "Command Shift C is not Copy"
    );
}

#[test]
fn option_arrows_move_by_word() {
    assert_eq!(
        press(KEY_LEFT, MOD_OPTION, FieldState::None),
        app(Key::Left, ctrl())
    );
    assert_eq!(
        press(KEY_RIGHT, MOD_OPTION, FieldState::None),
        app(Key::Right, ctrl())
    );
    assert_eq!(
        press(KEY_RIGHT, MOD_OPTION | MOD_SHIFT, FieldState::None),
        app(
            Key::Right,
            Modifiers {
                ctrl: true,
                shift: true,
                ..NO_MODS
            }
        ),
        "Shift still extends the selection"
    );
}

#[test]
fn command_arrows_go_to_line_ends() {
    assert_eq!(
        press(KEY_LEFT, MOD_COMMAND, FieldState::None),
        app(Key::Home, NO_MODS)
    );
    assert_eq!(
        press(KEY_RIGHT, MOD_COMMAND, FieldState::None),
        app(Key::End, NO_MODS)
    );
    assert_eq!(
        press(KEY_LEFT, MOD_COMMAND | MOD_SHIFT, FieldState::None),
        app(Key::Home, shift()),
        "Shift still extends the selection"
    );
}

#[test]
fn command_up_goes_to_the_text_start() {
    assert_eq!(
        press(KEY_UP, MOD_COMMAND, FieldState::None),
        app(Key::Home, ctrl())
    );
    assert_eq!(
        press(KEY_DOWN, MOD_COMMAND, FieldState::None),
        app(Key::End, ctrl())
    );
}

#[test]
fn command_bracket_is_back() {
    assert_eq!(
        typed('[', MOD_COMMAND, FieldState::None),
        Some(KeyAction::Back)
    );
    assert_eq!(
        typed('[', MOD_COMMAND, FieldState::Focused),
        Some(KeyAction::Back),
        "also while a field has the focus"
    );
    assert_eq!(
        typed(']', MOD_COMMAND, FieldState::None),
        Some(KeyAction::PassOn),
        "forward is not Back"
    );
    assert_eq!(
        typed('[', MOD_COMMAND | MOD_SHIFT, FieldState::None),
        Some(KeyAction::PassOn),
        "Command Shift [ is the system's"
    );
    assert_eq!(
        typed('[', MOD_COMMAND | MOD_OPTION, FieldState::None),
        Some(KeyAction::PassOn)
    );
}

#[test]
fn option_backspace_passes_on() {
    for (key, mods) in [
        (KEY_BACKSPACE, MOD_OPTION),
        (KEY_BACKSPACE, MOD_COMMAND),
        (KEY_BACKSPACE, MOD_CONTROL),
        (KEY_UP, MOD_OPTION),
        (KEY_HOME, MOD_OPTION),
        (KEY_ENTER, MOD_COMMAND),
        (KEY_ESCAPE, MOD_COMMAND),
        (KEY_LEFT, MOD_CONTROL),
        (KEY_LEFT, MOD_COMMAND | MOD_OPTION),
        (KEY_LEFT, MOD_CONTROL | MOD_OPTION),
    ] {
        assert_eq!(
            press(key, mods, FieldState::None),
            Some(KeyAction::PassOn),
            "key {key} with modifiers {mods}"
        );
    }
    assert_eq!(
        typed('a', MOD_CONTROL, FieldState::None),
        Some(KeyAction::PassOn),
        "a Control letter is the system's"
    );
    assert_eq!(
        typed('e', MOD_OPTION, FieldState::None),
        Some(KeyAction::PassOn),
        "an Option letter is an accent for the text system"
    );
}

#[test]
fn plain_keys_map_one_to_one() {
    for (code, key) in [
        (KEY_BACKSPACE, Key::Backspace),
        (KEY_DELETE, Key::Delete),
        (KEY_ENTER, Key::Enter),
        (KEY_TAB, Key::Tab),
        (KEY_ESCAPE, Key::Escape),
        (KEY_LEFT, Key::Left),
        (KEY_RIGHT, Key::Right),
        (KEY_UP, Key::Up),
        (KEY_DOWN, Key::Down),
        (KEY_HOME, Key::Home),
        (KEY_END, Key::End),
        (KEY_CONTEXT_MENU, Key::ContextMenu),
    ] {
        assert_eq!(press(code, 0, FieldState::None), app(key, NO_MODS));
        assert_eq!(
            press(code, MOD_SHIFT, FieldState::None),
            app(key, shift()),
            "Shift reaches the app"
        );
    }
    assert_eq!(
        typed('a', 0, FieldState::None),
        app(Key::Char('a'), NO_MODS)
    );
    assert_eq!(
        typed(' ', 0, FieldState::None),
        app(Key::Char(' '), NO_MODS)
    );
    assert_eq!(
        typed('é', 0, FieldState::None),
        app(Key::Char('é'), NO_MODS),
        "any scalar, not only ASCII"
    );
    assert_eq!(
        typed('😀', 0, FieldState::None),
        app(Key::Char('😀'), NO_MODS)
    );
}

#[test]
fn page_keys_map_on_apple() {
    assert_eq!((KEY_PAGE_UP, KEY_PAGE_DOWN), (13, 14));
    for field in [
        FieldState::None,
        FieldState::Focused,
        FieldState::FocusedBare,
    ] {
        assert_eq!(
            press(KEY_PAGE_UP, 0, field),
            app(Key::PageUp, NO_MODS),
            "{field:?}"
        );
        assert_eq!(
            press(KEY_PAGE_DOWN, MOD_SHIFT, field),
            app(Key::PageDown, shift()),
            "{field:?}"
        );
    }
    // With Command, Control or Option they are the system's, as other keys outside the table.
    for modifiers in [MOD_COMMAND, MOD_CONTROL, MOD_OPTION] {
        assert_eq!(
            press(KEY_PAGE_DOWN, modifiers, FieldState::None),
            Some(KeyAction::PassOn),
            "modifiers {modifiers}"
        );
    }
    assert_eq!(
        press(KEY_PAGE_UP, 0, FieldState::Composing),
        Some(KeyAction::PassOn),
        "the input method owns it while it composes"
    );
}

#[test]
fn repeat_and_soft_reach_the_event() {
    let repeated = KeyEvent::new(Key::Right, NO_MODS).with_repeat(true);
    assert_eq!(
        key_action(KEY_RIGHT, 0, 0, true, false, FieldState::None),
        Some(KeyAction::App(repeated))
    );
    let soft = KeyEvent::new(Key::Backspace, NO_MODS)
        .with_repeat(true)
        .with_soft(true);
    assert_eq!(
        key_action(KEY_BACKSPACE, 0, 0, true, true, FieldState::None),
        Some(KeyAction::App(soft))
    );
    let plain = KeyEvent::new(Key::Right, NO_MODS);
    assert_eq!(
        key_action(KEY_RIGHT, 0, 0, false, false, FieldState::None),
        Some(KeyAction::App(plain))
    );
}

#[test]
fn soft_is_refused_for_any_other_key() {
    let soft = |key, character, modifiers| {
        key_action(key, character, modifiers, false, true, FieldState::None)
    };
    assert!(soft(KEY_BACKSPACE, 0, 0).is_some(), "a soft Backspace");
    assert_eq!(soft(KEY_ESCAPE, 0, 0), None, "a soft Escape");
    assert_eq!(
        soft(KEY_CHARACTER, u32::from('a'), 0),
        None,
        "a soft character"
    );
    assert_eq!(
        soft(KEY_BACKSPACE, 0, MOD_SHIFT),
        None,
        "a soft Shift Backspace"
    );
    assert_eq!(soft(KEY_BACKSPACE, 0, MOD_COMMAND), None);
    for code in ALL_KEYS
        .into_iter()
        .filter(|&code| code != KEY_BACKSPACE && code != KEY_CHARACTER)
    {
        assert_eq!(soft(code, 0, 0), None, "a soft key {code}");
    }
    for field in [FieldState::Focused, FieldState::Composing] {
        assert_eq!(
            key_action(KEY_ESCAPE, 0, 0, false, true, field),
            None,
            "a soft Escape with {field:?}"
        );
    }
}

#[test]
fn a_repeated_back_key_passes_on() {
    assert_eq!(
        typed('[', MOD_COMMAND, FieldState::None),
        Some(KeyAction::Back),
        "the first press goes back"
    );
    assert_eq!(
        key_action(
            KEY_CHARACTER,
            u32::from('['),
            MOD_COMMAND,
            true,
            false,
            FieldState::None
        ),
        Some(KeyAction::PassOn),
        "a repeat of Command-[ does not"
    );
    assert_eq!(
        key_action(
            KEY_CHARACTER,
            u32::from('['),
            MOD_COMMAND,
            true,
            false,
            FieldState::Focused
        ),
        Some(KeyAction::PassOn)
    );
}

#[test]
fn escape_in_a_field_passes_on() {
    assert_eq!(
        press(KEY_ESCAPE, 0, FieldState::Focused),
        Some(KeyAction::PassOn),
        "the field keeps the focus"
    );
    assert_eq!(
        press(KEY_ESCAPE, MOD_SHIFT, FieldState::Focused),
        Some(KeyAction::PassOn)
    );
    assert_eq!(
        press(KEY_ESCAPE, 0, FieldState::None),
        app(Key::Escape, NO_MODS),
        "with no field it is the app's, and then Back"
    );
}

#[test]
fn unknown_codes_and_bits_are_refused() {
    for bad in [-1, 15, 16, 99, i32::MIN, i32::MAX] {
        assert_eq!(press(bad, 0, FieldState::None), None, "key {bad}");
    }
    for bad in [16, 32, 0x10, 0x100, -1, i32::MIN, i32::MAX] {
        assert_eq!(
            press(KEY_LEFT, bad, FieldState::None),
            None,
            "modifiers {bad}"
        );
        assert_eq!(typed('a', bad, FieldState::None), None, "modifiers {bad}");
    }
    for code in ALL_KEYS.into_iter().filter(|&code| code != KEY_CHARACTER) {
        assert_eq!(
            key_action(code, u32::from('a'), 0, false, false, FieldState::None),
            None,
            "a character with key {code}"
        );
    }
    assert_eq!(
        key_action(KEY_CHARACTER, 0, 0, false, false, FieldState::None),
        None,
        "a character key with no character"
    );
}

#[test]
fn a_control_character_is_refused() {
    for control in [
        0x01, 0x08, 0x09, 0x0A, 0x0D, 0x1B, 0x1F, 0x7F, 0x80, 0x85, 0x9F,
    ] {
        assert_eq!(
            key_action(KEY_CHARACTER, control, 0, false, false, FieldState::None),
            None,
            "U+{control:04X}"
        );
    }
}

#[test]
fn a_surrogate_character_is_refused() {
    for bad in [
        0xD800,
        0xDBFF,
        0xDC00,
        0xDFFF,
        0x11_0000,
        0x7FFF_FFFF,
        u32::MAX,
    ] {
        assert_eq!(
            key_action(KEY_CHARACTER, bad, 0, false, false, FieldState::None),
            None,
            "{bad:#X}"
        );
    }
}

#[test]
fn a_plain_character_in_a_field_passes_on() {
    for mods in [0, MOD_SHIFT, MOD_OPTION, MOD_OPTION | MOD_SHIFT] {
        assert_eq!(
            typed('a', mods, FieldState::Focused),
            Some(KeyAction::PassOn),
            "modifiers {mods}: the text system types it"
        );
    }
    assert_eq!(
        typed(' ', 0, FieldState::Focused),
        Some(KeyAction::PassOn),
        "Space is a character too"
    );
    assert_eq!(
        typed('a', 0, FieldState::None),
        app(Key::Char('a'), NO_MODS),
        "with no field it reaches the app"
    );
}

#[test]
fn command_letters_in_a_field_reach_the_app() {
    assert_eq!(
        typed('c', MOD_COMMAND, FieldState::Focused),
        app(Key::Char('c'), ctrl())
    );
    assert_eq!(
        press(KEY_LEFT, MOD_COMMAND, FieldState::Focused),
        app(Key::Home, NO_MODS)
    );
    assert_eq!(
        press(KEY_LEFT, MOD_OPTION, FieldState::Focused),
        app(Key::Left, ctrl())
    );
    for code in [KEY_TAB, KEY_ENTER, KEY_BACKSPACE, KEY_LEFT, KEY_DOWN] {
        assert!(
            matches!(press(code, 0, FieldState::Focused), Some(KeyAction::App(_))),
            "key {code} in a field goes to the app first"
        );
    }
}

#[test]
fn every_hardware_key_passes_on_while_composing() {
    for code in ALL_KEYS {
        let character = if code == KEY_CHARACTER {
            u32::from('a')
        } else {
            0
        };
        for modifiers in 0..=0xF {
            assert_eq!(
                key_action(
                    code,
                    character,
                    modifiers,
                    false,
                    false,
                    FieldState::Composing
                ),
                Some(KeyAction::PassOn),
                "key {code} with modifiers {modifiers}"
            );
            assert_eq!(
                key_action(
                    code,
                    character,
                    modifiers,
                    true,
                    false,
                    FieldState::Composing
                ),
                Some(KeyAction::PassOn),
                "a repeat of key {code} with modifiers {modifiers}"
            );
        }
    }
    assert_eq!(
        typed('[', MOD_COMMAND, FieldState::Composing),
        Some(KeyAction::PassOn),
        "even Back"
    );
}

#[test]
fn a_composing_field_still_refuses_bad_values() {
    assert_eq!(press(99, 0, FieldState::Composing), None);
    assert_eq!(press(KEY_LEFT, 16, FieldState::Composing), None);
    assert_eq!(
        key_action(KEY_CHARACTER, 0x1B, 0, false, false, FieldState::Composing),
        None
    );
}

#[test]
fn a_soft_key_is_handled_while_composing() {
    let event = KeyEvent::new(Key::Backspace, NO_MODS).with_soft(true);
    assert_eq!(
        key_action(KEY_BACKSPACE, 0, 0, false, true, FieldState::Composing),
        Some(KeyAction::App(event))
    );
}

#[test]
fn keys_without_a_field_reach_the_app() {
    for code in ALL_KEYS.into_iter().filter(|&code| code != KEY_CHARACTER) {
        assert!(
            matches!(press(code, 0, FieldState::None), Some(KeyAction::App(_))),
            "key {code}"
        );
    }
    assert_eq!(
        typed('a', 0, FieldState::None),
        app(Key::Char('a'), NO_MODS)
    );
}

#[test]
fn a_bare_field_takes_characters_itself() {
    // A field has the focus but the text input view does not hold the keyboard: nothing would
    // type the character through `insertText`, so the app does.
    assert_eq!(
        typed('a', 0, FieldState::FocusedBare),
        app(Key::Char('a'), NO_MODS)
    );
    assert_eq!(
        press(KEY_ESCAPE, 0, FieldState::FocusedBare),
        Some(KeyAction::PassOn),
        "Escape still stays with the field"
    );
    assert!(
        matches!(
            press(KEY_BACKSPACE, 0, FieldState::FocusedBare),
            Some(KeyAction::App(_))
        ),
        "every other key goes to the app first, as with the text view"
    );
    assert_eq!(
        typed('a', 0, FieldState::Focused),
        Some(KeyAction::PassOn),
        "with the text view held, the text system types it"
    );
}

#[test]
fn command_v_in_a_field_goes_to_uikit() {
    // UIKit's `paste(_:)` then reads the pasteboard inside the system's paste action.
    for letter in ['v', 'V'] {
        assert_eq!(
            typed(letter, MOD_COMMAND, FieldState::Focused),
            Some(KeyAction::PassOn),
            "Command {letter} in a field"
        );
    }
    assert_eq!(
        typed('v', MOD_COMMAND, FieldState::None),
        app(Key::Char('v'), ctrl()),
        "with no field it stays the app's"
    );
    assert_eq!(
        typed('v', MOD_COMMAND, FieldState::FocusedBare),
        app(Key::Char('v'), ctrl()),
        "with no text view nothing else would paste"
    );
    for letter in ['a', 'c', 'x'] {
        assert_eq!(
            typed(letter, MOD_COMMAND, FieldState::Focused),
            app(Key::Char(letter), ctrl()),
            "Command {letter} in a field stays the app's"
        );
    }
}

#[test]
fn control_command_s_is_the_sidebars_key() {
    let sidebar = app(
        Key::Char('s'),
        Modifiers {
            ctrl: true,
            meta: true,
            ..NO_MODS
        },
    );
    let both = MOD_CONTROL | MOD_COMMAND;
    for field in [
        FieldState::None,
        FieldState::Focused,
        FieldState::FocusedBare,
    ] {
        assert_eq!(typed('s', both, field), sidebar, "{field:?}");
    }
    assert_eq!(typed('S', both, FieldState::None), sidebar, "Caps Lock");
    let held = key_action(
        KEY_CHARACTER,
        u32::from('s'),
        both,
        true,
        false,
        FieldState::None,
    );
    assert!(
        matches!(held, Some(KeyAction::App(event)) if event.repeat),
        "a held key repeats as any other"
    );
    for (letter, mods) in [
        ('s', MOD_COMMAND),
        ('s', MOD_CONTROL),
        ('s', both | MOD_SHIFT),
        ('s', both | MOD_OPTION),
        ('d', both),
        ('c', both),
    ] {
        assert_eq!(
            typed(letter, mods, FieldState::None),
            Some(KeyAction::PassOn),
            "{letter} with {mods}"
        );
    }
    assert_eq!(
        typed('s', both, FieldState::Composing),
        Some(KeyAction::PassOn),
        "the input method owns the keys"
    );
}

#[test]
fn a_shown_menu_gets_escape_and_space() {
    let space = u32::from(' ');
    for field in [FieldState::Focused, FieldState::FocusedBare] {
        for (key, character) in [(KEY_ESCAPE, 0), (KEY_CHARACTER, space)] {
            assert_eq!(
                state_for_menu(key, character, 0, field, true),
                FieldState::None,
                "{field:?}, key {key}: the app's, as with no field"
            );
            assert_eq!(
                state_for_menu(key, character, 0, field, false),
                field,
                "{field:?}, key {key}: no menu shows"
            );
        }
        // What is typed stays the text system's, and so does every key with a modifier.
        for (key, character, modifiers) in [
            (KEY_CHARACTER, u32::from('a'), 0),
            (KEY_CHARACTER, 0xA0, 0),
            (KEY_CHARACTER, space, MOD_SHIFT),
            (KEY_CHARACTER, space, MOD_OPTION),
            (KEY_ESCAPE, 0, MOD_COMMAND),
            (KEY_DOWN, 0, 0),
        ] {
            assert_eq!(
                state_for_menu(key, character, modifiers, field, true),
                field,
                "key {key} with {modifiers}"
            );
        }
    }
    for field in [FieldState::Composing, FieldState::None] {
        assert_eq!(
            state_for_menu(KEY_ESCAPE, 0, 0, field, true),
            field,
            "a composition keeps its keys"
        );
    }
}
