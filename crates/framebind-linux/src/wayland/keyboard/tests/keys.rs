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
        latin: true,
        shift_used: false,
    }
}

/// A key of a Latin layout that types `character`, and `base` with nothing held.
fn typing(character: char, base: Option<char>) -> PressedKey {
    PressedKey {
        symbol: 0x0100_0000 + u32::from(character),
        character: Some(character),
        base,
        repeats: true,
        latin: true,
        shift_used: false,
    }
}

/// [`typing`] on a layout that is not Latin.
fn typing_other(character: char) -> PressedKey {
    PressedKey {
        latin: false,
        ..typing(character, Some(character))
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
                assert_eq!(event.modifiers.ctrl, mods.ctrl);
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
    assert_eq!((event.key, event.modifiers.shift), (Key::Tab, true));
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
        let mods = keyboard.event().modifiers;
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
    assert_eq!(keyboard.event().modifiers, NONE);
}

#[test]
fn a_shortcut_works_on_every_layout() {
    let key = |pressed: PressedKey, code| event_of(&pressed, code, CTRL).map(|event| event.key);
    for (pressed, code, expected, layout) in [
        (typing_other('с'), CODE_C, 'c', "Russian, by place"),
        (typing('&', Some('&')), CODE_1, '1', "French, the digit row"),
        (typing('é', Some('é')), CODE_1 + 1, '2', "French"),
        // On a French layout the key at the US `q` types `a`.
        (typing('a', Some('a')), 16, 'a', "French, its own letter"),
        (typing('ö', Some('ö')), 39, 'ö', "German, no letter place"),
        (typing('7', None), 71, '7', "the keypad with Num Lock"),
    ] {
        assert_eq!(key(pressed, code), Some(Key::Char(expected)), "{layout}");
    }
}

/// The characters of a layout's letter places with nothing held: the rows from `q`, `a` and
/// `z`, with `\0` for a key that has none (a dead key).
fn places_of(rows: [&str; 3]) -> impl Fn(u32) -> Option<char> {
    let firsts = [16, 30, 44];
    let table: Vec<(u32, char)> = rows
        .iter()
        .zip(firsts)
        .flat_map(|(row, first)| (first..).zip(row.chars()))
        .collect();
    move |code| {
        let found = table.iter().find(|(place, _)| *place == code);
        found.map(|(_, c)| *c).filter(|c| *c != '\0')
    }
}

const US: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const TURKISH_F: [&str; 3] = ["fgğıodrnhp", "uieaütkml", "jövcçzs"];
const BEPO: [&str; 3] = ["bépoè\0vdlj", "auie,ctsr", "àyx.k'q"];
const GREEK: [&str; 3] = [";ςερτυθιοπ", "ασδφγηξκλ", "ζχψωβνμ"];
const HEBREW: [&str; 3] = [
    "/'\u{5E7}\u{5E8}\u{5D0}\u{5D8}\u{5D5}\u{5DF}\u{5DD}\u{5E4}",
    "\u{5E9}\u{5D3}\u{5D2}\u{5DB}\u{5E2}\u{5D9}\u{5D7}\u{5DC}\u{5DA}",
    "\u{5D6}\u{5E1}\u{5D1}\u{5D4}\u{5E0}\u{5DE}\u{5E6}",
];
const RUSSIAN: [&str; 3] = ["йцукенгшщз", "фывапролд", "ячсмить"];

#[test]
fn a_layout_is_latin_by_its_letter_places() {
    for (rows, latin, layout) in [
        (US, true, "US"),
        (TURKISH_F, true, "Turkish F"),
        (BEPO, true, "BÉPO"),
        (GREEK, false, "Greek"),
        (HEBREW, false, "Hebrew"),
        (RUSSIAN, false, "Russian"),
        (["", "", ""], false, "no letter"),
        // A virtual keyboard's keymap holds only the keys it types.
        (["", "", "\0\0c"], true, "one letter"),
        // The edge: more ASCII letters, not as many.
        (["qwertyuiop", "asdфывапр", "ячсмить"], false, "13 and 13"),
        (["qwertyuiop", "asdfывапр", "ячсмить"], true, "14 and 12"),
    ] {
        assert_eq!(holds_latin_letters(places_of(rows)), latin, "{layout}");
    }
}

/// The key at `code` on the layout of `rows`, Ctrl held: what its shortcut is named by.
fn shortcut_on(rows: [&str; 3], code: u32) -> Option<Key> {
    let places = places_of(rows);
    let base = places(code);
    let pressed = PressedKey {
        symbol: base.map_or(DEAD_CIRCUMFLEX, |c| 0x0100_0000 + u32::from(c)),
        character: base,
        base,
        repeats: true,
        latin: holds_latin_letters(places),
        shift_used: false,
    };
    event_of(&pressed, code, CTRL).map(|event| event.key)
}

#[test]
fn a_latin_layout_names_its_own_letters() {
    let (e, w, t, y, z, x) = (18, 17, 20, 21, 44, 45);
    for (rows, code, expected, layout) in [
        (TURKISH_F, x, Some('ö'), "Turkish F Ctrl+Ö, not Ctrl+X"),
        (TURKISH_F, e, Some('ğ'), "Turkish F Ctrl+Ğ"),
        (
            TURKISH_F,
            47,
            Some('c'),
            "Turkish F Ctrl+C at its own place",
        ),
        (BEPO, w, Some('é'), "BÉPO Ctrl+É"),
        (BEPO, z, Some('à'), "BÉPO Ctrl+À"),
        (BEPO, t, Some('è'), "BÉPO Ctrl+È"),
        (BEPO, y, None, "BÉPO's dead ^ names nothing"),
        (GREEK, 16, Some('q'), "Greek Ctrl+Q"),
        (HEBREW, 16, Some('q'), "Hebrew Ctrl+Q"),
        (HEBREW, w, Some('w'), "Hebrew Ctrl+W"),
        (RUSSIAN, 46, Some('c'), "Russian Ctrl+C"),
    ] {
        assert_eq!(shortcut_on(rows, code), expected.map(Key::Char), "{layout}");
    }
}

#[test]
fn shift_the_keypad_used_is_not_held() {
    let mut keyboard = keyboard();
    for (mask, key, shift) in [
        (NUM_LOCK | SHIFT, Key::Insert, false),
        (NUM_LOCK, Key::Char('0'), false),
        (SHIFT, Key::Char('0'), false),
        (0, Key::Insert, false),
    ] {
        keyboard.hold(mask);
        assert_eq!(keyboard.tap(CODE_KP_0), [Step::Key(key)], "{mask}");
        assert_eq!(keyboard.event().modifiers.shift, shift, "{mask}");
    }
    // Shift that chose no keysym stays.
    keyboard.hold(SHIFT);
    keyboard.tap(CODE_INSERT);
    let event = keyboard.event();
    assert_eq!((event.key, event.modifiers.shift), (Key::Insert, true));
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
