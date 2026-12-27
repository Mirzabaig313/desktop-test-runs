//! The table from virtual keys to keys, and the modifiers.

use framebind_core::{Key, Modifiers};

use super::*;

mod route;

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
const ALT: Modifiers = Modifiers { alt: true, ..NONE };
/// How Windows reports AltGr.
const ALT_GR: Modifiers = Modifiers {
    ctrl: true,
    alt: true,
    ..NONE
};

#[test]
fn every_named_key_has_its_virtual_key() {
    let table = [
        (0x08, Key::Backspace),
        (0x09, Key::Tab),
        (0x0D, Key::Enter),
        (0x1B, Key::Escape),
        (0x21, Key::PageUp),
        (0x22, Key::PageDown),
        (0x23, Key::End),
        (0x24, Key::Home),
        (0x25, Key::Left),
        (0x26, Key::Up),
        (0x27, Key::Right),
        (0x28, Key::Down),
        (0x2D, Key::Insert),
        (0x2E, Key::Delete),
        (0x5D, Key::ContextMenu),
    ];
    for (virtual_key, key) in table {
        for mods in [NONE, SHIFT, CTRL, ALT] {
            assert_eq!(key_of(virtual_key, mods, None), Some(key));
        }
    }
    let named = (0..=u16::MAX)
        .filter(|&virtual_key| key_of(virtual_key, NONE, Some('x')).is_some())
        .count();
    // The function keys have a test of their own.
    assert_eq!(named, table.len() + 24, "and no other key is named");
}

#[test]
fn function_keys_go_from_1_to_24() {
    for (virtual_key, number) in (0x70..=0x87).zip(1..=24) {
        for mods in [NONE, CTRL, ALT] {
            assert_eq!(key_of(virtual_key, mods, None), Some(Key::F(number)));
        }
    }
    // The keys beside them: the last numpad key, and one Windows reserves.
    for virtual_key in [0x6F, 0x88] {
        assert_eq!(key_of(virtual_key, NONE, None), None);
    }
}

#[test]
fn shift_f10_is_the_context_menu_key() {
    assert_eq!(key_of(0x79, SHIFT, None), Some(Key::ContextMenu));
    assert_eq!(
        key_of(0x78, SHIFT, None),
        Some(Key::F(9)),
        "Shift+F9 is not"
    );
}

#[test]
fn control_resolves_letters_and_digits() {
    let letters = (0x41..=0x5A).zip('a'..='z');
    let digits = (0x30..=0x39).zip('0'..='9');
    for (virtual_key, character) in letters.chain(digits) {
        // The virtual key names it, whatever the layout types: a Greek key is a Latin letter.
        for base in [None, Some('\u{3b1}')] {
            assert_eq!(key_of(virtual_key, CTRL, base), Some(Key::Char(character)));
        }
        // Without Ctrl the character comes as WM_CHAR, and so does AltGr's.
        for mods in [NONE, SHIFT, ALT, ALT_GR] {
            assert_eq!(key_of(virtual_key, mods, None), None);
        }
    }
}

#[test]
fn control_takes_a_keys_base_character() {
    // VK_OEM_COMMA, VK_OEM_PLUS, VK_OEM_MINUS, VK_OEM_2, VK_SPACE and VK_NUMPAD0 on a US layout.
    let keys = [
        (0xBC, ','),
        (0xBB, '='),
        (0xBD, '-'),
        (0xBF, '/'),
        (0x20, ' '),
        (0x60, '0'),
    ];
    for (virtual_key, character) in keys {
        let key = |mods| key_of(virtual_key, mods, Some(character));
        assert_eq!(key(CTRL), Some(Key::Char(character)));
        let with_shift = Modifiers {
            shift: true,
            ..CTRL
        };
        assert_eq!(key(with_shift), Some(Key::Char(character)));
        // Without Ctrl the character comes in a message of its own, and AltGr types text.
        for mods in [NONE, SHIFT, ALT, ALT_GR] {
            assert_eq!(key(mods), None);
        }
    }
    assert_eq!(key_of(0x11, CTRL, None), None, "a lone Ctrl is no key");
}

#[test]
fn a_base_character_comes_from_the_layout() {
    for (mapped, character) in [
        (0x2C, ','),
        (0x41, 'a'),
        (0xD6, '\u{f6}'),
        // Two characters in lower case, so it stays.
        (0x130, '\u{130}'),
        // A dead apostrophe.
        (0x8000_0027, '\''),
    ] {
        assert_eq!(base_character(mapped), Some(character));
    }
    // No character, a control character, half a pair, and numbers no layout gives.
    for mapped in [0, 0x08, 0x7F, 0xD800, 0x1_0041, 0x8000_0000, u32::MAX] {
        assert_eq!(base_character(mapped), None);
    }
}

#[test]
fn a_system_character_is_a_shortcut() {
    let event = system_character_event('Q', NONE, true);
    assert_eq!((event.key, event.modifiers), (Key::Char('q'), ALT));
    assert!(event.repeat);
    let with_shift = system_character_event('Q', SHIFT, false);
    assert!(with_shift.modifiers.shift && with_shift.modifiers.alt);
}

#[test]
fn the_high_bit_of_a_state_is_held() {
    // Bit 15 is down; bit 0 is toggled (Caps Lock on).
    let (down, up, toggled) = (i16::MIN, 0, 1);
    assert_eq!(modifiers([down, up, toggled, up, up]), SHIFT);
    assert_eq!(modifiers([up, down, up, up, up]), CTRL);
    assert_eq!(modifiers([toggled, up, down, up, up]), ALT);
    for state in [[up, up, up, down, up], [up, up, up, up, down]] {
        assert_eq!(modifiers(state), Modifiers { meta: true, ..NONE });
    }
}

#[test]
fn an_alt_gr_character_has_no_control() {
    let mods = |held| character_event('@', held, false).modifiers;
    assert_eq!(mods(ALT_GR), NONE, "the layout applied both");
    assert_eq!(
        mods(Modifiers {
            shift: true,
            ..ALT_GR
        }),
        SHIFT
    );
    assert_eq!(mods(CTRL), CTRL);
    let event = character_event('@', NONE, true);
    assert_eq!((event.key, event.repeat), (Key::Char('@'), true));
}
