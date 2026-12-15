//! What each key is for the app: its name, its character, and the one a shortcut names it by.

use framebind_core::{Key, KeyCode, Modifiers};

use super::super::PressedKey;
use super::super::fake::*;
use super::super::keys::*;
use super::{Step, keyboard, typed};

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };

/// A key with a keysym and no character.
fn bare(symbol: u32) -> PressedKey {
    PressedKey {
        symbol,
        character: None,
        base: None,
        repeats: true,
    }
}

/// A key that types `character`, and `base` with nothing held.
fn typing(character: char, base: Option<char>) -> PressedKey {
    PressedKey {
        symbol: 0x0100_0000 + u32::from(character),
        character: Some(character),
        base,
        repeats: true,
    }
}

#[test]
fn a_named_keysym_is_its_key() {
    for (symbols, key) in [
        (&[BACKSPACE][..], Key::Backspace),
        (&[TAB, KP_TAB, ISO_LEFT_TAB], Key::Tab),
        (&[RETURN, KP_ENTER, ISO_ENTER], Key::Enter),
        (&[ESCAPE], Key::Escape),
        (&[DELETE, KP_DELETE], Key::Delete),
        (&[INSERT, KP_INSERT], Key::Insert),
        (&[HOME, KP_HOME], Key::Home),
        (&[END, KP_END], Key::End),
        (&[LEFT, KP_LEFT], Key::Left),
        (&[RIGHT, KP_RIGHT], Key::Right),
        (&[UP, KP_UP], Key::Up),
        (&[DOWN, KP_DOWN], Key::Down),
        (&[PRIOR, KP_PRIOR], Key::PageUp),
        (&[NEXT, KP_NEXT], Key::PageDown),
        (&[MENU], Key::ContextMenu),
        (&[F1], Key::F(1)),
        (&[F10], Key::F(10)),
        (&[F24], Key::F(24)),
    ] {
        for symbol in symbols {
            for mods in [NONE, CTRL] {
                let event = event_of(&bare(*symbol), 0, mods).expect("a named key");
                assert_eq!(event.key, key, "{symbol:#x}");
                assert_eq!(event.mods.ctrl, mods.ctrl);
            }
        }
    }
}

#[test]
fn a_key_with_no_use_is_dropped() {
    // Modifiers, a dead key, the Compose key, F25 and a media key.
    for symbol in [
        SHIFT_L,
        CONTROL_L,
        ALT_L,
        ISO_LEVEL3_SHIFT,
        DEAD_ACUTE,
        MULTI_KEY,
        F24 + 1,
        0x1008_FF13,
        0,
    ] {
        for mods in [NONE, CTRL] {
            assert!(event_of(&bare(symbol), 0, mods).is_none(), "{symbol:#x}");
        }
    }
}

#[test]
fn shift_tab_keeps_its_shift() {
    let event = event_of(&bare(ISO_LEFT_TAB), CODE_TAB, NONE).expect("a named key");
    assert_eq!((event.key, event.mods.shift), (Key::Tab, true));
    assert_eq!(event.code.usage(), KeyCode::TAB.usage());
}

#[test]
fn shift_f10_is_the_context_menu_key() {
    let mut keyboard = keyboard();
    assert_eq!(keyboard.tap(CODE_F10), [Step::Key(Key::F(10))]);
    keyboard.hold(SHIFT);
    assert_eq!(keyboard.tap(CODE_F10), [Step::Key(Key::ContextMenu)]);
}

#[test]
fn a_shortcut_names_the_unshifted_key() {
    let mut keyboard = keyboard();
    for mask in [CONTROL, ALT, LOGO] {
        keyboard.hold(mask);
        assert_eq!(keyboard.tap(CODE_C), [typed('c')]);
        keyboard.hold(mask | SHIFT);
        assert_eq!(keyboard.tap(CODE_C), [typed('c')], "in lower case");
        assert_eq!(keyboard.tap(CODE_1), [typed('1')], "and not as `!`");
        let mods = keyboard.event().mods;
        assert!(mods.shift);
        assert_eq!(
            (mods.ctrl, mods.alt, mods.meta),
            (mask == CONTROL, mask == ALT, mask == LOGO)
        );
    }
}

#[test]
fn a_character_of_alt_gr_is_text() {
    let mut keyboard = keyboard();
    keyboard.hold(LEVEL3);
    assert_eq!(keyboard.tap(CODE_E), [typed('€')]);
    assert_eq!(keyboard.event().mods, NONE);
}

#[test]
fn a_shortcut_works_on_every_layout() {
    let key = |pressed: PressedKey, code| event_of(&pressed, code, CTRL).map(|event| event.key);
    for (pressed, code, expected, layout) in [
        (typing('с', Some('с')), CODE_C, 'c', "Russian, by place"),
        (typing('&', Some('&')), CODE_1, '1', "French, the digit row"),
        (typing('é', Some('é')), CODE_1 + 1, '2', "French"),
        // On a French layout the key at the US `q` types `a`.
        (typing('a', Some('a')), 16, 'a', "French, its own letter"),
        (typing('ö', Some('ö')), 39, 'ö', "German, no letter there"),
        (typing('7', None), 71, '7', "the keypad with Num Lock"),
    ] {
        assert_eq!(key(pressed, code), Some(Key::Char(expected)), "{layout}");
    }
}

#[test]
fn a_control_character_types_nothing() {
    for c in ['\u{3}', '\r', '\u{7F}', '\u{85}'] {
        for mods in [NONE, CTRL] {
            assert!(event_of(&typing(c, Some(c)), 0, mods).is_none());
        }
    }
}

#[test]
fn a_dead_key_shows_its_accent() {
    let shows = |symbol| waiting_character(&bare(symbol));
    assert_eq!(shows(DEAD_GRAVE), Some('`'));
    assert_eq!(shows(DEAD_ACUTE), Some('´'));
    assert_eq!(shows(DEAD_CIRCUMFLEX), Some('^'));
    assert_eq!(shows(DEAD_CURRENCY), Some('¤'));
    assert_eq!(shows(DEAD_GREEK), Some('µ'));
    assert_eq!(shows(MULTI_KEY), None);
    for symbol in DEAD_GRAVE..=DEAD_CURRENCY {
        assert_ne!(shows(symbol), Some('\0'), "{symbol:#x}");
    }
    assert_eq!(waiting_character(&typing('a', None)), Some('a'));
}
