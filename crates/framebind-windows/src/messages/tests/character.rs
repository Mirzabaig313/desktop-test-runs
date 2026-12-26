//! Characters: UTF-16 units joined strictly, and the kept half of a pair wiped.

use framebind_core::image::Zeroizing;

use super::super::character::*;

/// The two halves of U+1F600.
const HIGH: usize = 0xD83D;
const LOW: usize = 0xDE00;
/// `lparam` of a first press, and of a held key's repeat.
const FIRST: isize = 1;
const REPEAT: isize = 1 | 1 << 30;

/// What a unit sent as `WM_CHAR` does.
fn unit(characters: &mut Characters, unit: usize) -> CharacterStep {
    characters
        .take(WM_CHAR, unit, FIRST)
        .expect("a character message")
}

fn typed(character: char) -> CharacterStep {
    CharacterStep::Typed {
        character,
        repeat: false,
        system: false,
    }
}

#[test]
fn a_character_is_typed() {
    let mut characters = Characters::new();
    for (code, character) in [
        (0x61, 'a'),
        (0xE9, '\u{e9}'),
        (0x20, ' '),
        (0xFFFD, '\u{fffd}'),
    ] {
        assert!(unit(&mut characters, code) == typed(character));
    }
}

#[test]
fn a_surrogate_pair_joins() {
    let mut characters = Characters::new();
    assert!(unit(&mut characters, HIGH) == CharacterStep::Waiting);
    assert!(unit(&mut characters, LOW) == typed('\u{1F600}'));
    // The half is used: a second low half is alone.
    assert!(unit(&mut characters, LOW) == CharacterStep::Refused);
}

#[test]
fn a_lone_surrogate_char_is_refused() {
    let mut characters = Characters::new();
    for low in [0xDC00, LOW, 0xDFFF] {
        assert!(unit(&mut characters, low) == CharacterStep::Refused);
    }
    // A high half with no low half after it types nothing, and the next character stands.
    assert!(unit(&mut characters, HIGH) == CharacterStep::Waiting);
    assert!(unit(&mut characters, 0x61) == typed('a'));
    assert!(unit(&mut characters, LOW) == CharacterStep::Refused);
}

#[test]
fn a_second_high_half_replaces_the_first() {
    let mut characters = Characters::new();
    unit(&mut characters, 0xD800);
    assert!(unit(&mut characters, HIGH) == CharacterStep::Waiting);
    assert!(unit(&mut characters, LOW) == typed('\u{1F600}'));
}

#[test]
fn a_control_character_is_refused() {
    let mut characters = Characters::new();
    // Ctrl+A, Backspace, Tab, Enter, Escape, Ctrl+Backspace and a C1 code: each is a key.
    for code in [0x00, 0x01, 0x08, 0x09, 0x0A, 0x0D, 0x1B, 0x7F, 0x85] {
        assert!(unit(&mut characters, code) == CharacterStep::Refused);
    }
}

#[test]
fn a_unit_past_sixteen_bits_is_refused() {
    let mut characters = Characters::new();
    unit(&mut characters, HIGH);
    for code in [0x1_0061, 0x1_F600, usize::MAX] {
        assert!(unit(&mut characters, code) == CharacterStep::Refused);
    }
    assert!(
        unit(&mut characters, LOW) == CharacterStep::Refused,
        "the kept half went with the bad unit"
    );
}

#[test]
fn a_held_character_repeats() {
    let step = Characters::new().take(WM_CHAR, 0x61, REPEAT);
    assert!(
        step == Some(CharacterStep::Typed {
            character: 'a',
            repeat: true,
            system: false,
        })
    );
}

#[test]
fn a_character_with_alt_is_a_system_one() {
    let mut characters = Characters::new();
    let step = characters.take(WM_SYSCHAR, 0x71, REPEAT);
    assert!(
        step == Some(CharacterStep::Typed {
            character: 'q',
            repeat: true,
            system: true,
        })
    );
    // Alt+Enter and Alt+Escape are keys.
    for code in [0x0D, 0x1B] {
        assert!(characters.take(WM_SYSCHAR, code, FIRST) == Some(CharacterStep::Refused));
    }
}

#[test]
fn another_message_is_no_character() {
    let mut characters = Characters::new();
    unit(&mut characters, HIGH);
    // WM_KEYDOWN, WM_DEADCHAR, WM_SYSDEADCHAR and WM_UNICHAR.
    for msg in [0x0100, 0x0103, 0x0107, 0x0109, 0, u32::MAX] {
        assert!(characters.take(msg, 0x61, FIRST).is_none());
    }
    // SendInput puts a key message between the halves of a pair.
    assert!(unit(&mut characters, LOW) == typed('\u{1F600}'));
}

#[test]
fn a_kept_half_is_wiped() {
    let wipes = |act: fn(&mut Characters)| {
        let mut characters = Characters::new();
        unit(&mut characters, HIGH);
        let before = half_wipes();
        act(&mut characters);
        half_wipes() - before
    };
    let used = |characters: &mut Characters| {
        unit(characters, LOW);
    };
    let replaced = |characters: &mut Characters| {
        unit(characters, HIGH);
    };
    let followed_by_a_letter = |characters: &mut Characters| {
        unit(characters, 0x61);
    };
    assert_eq!(wipes(used), 1);
    assert_eq!(wipes(replaced), 1);
    assert_eq!(wipes(followed_by_a_letter), 1);
    assert_eq!(wipes(Characters::forget), 1);
    // A drop is the wiping type's own.
    let characters = Characters::new();
    let _: &Zeroizing<Option<u16>> = characters.kept_half();
}

#[test]
fn forgetting_drops_the_kept_half() {
    let mut characters = Characters::new();
    unit(&mut characters, HIGH);
    characters.forget();
    assert!(unit(&mut characters, LOW) == CharacterStep::Refused);
}

#[test]
fn a_character_never_prints() {
    let mut characters = Characters::new();
    unit(&mut characters, HIGH);
    assert_eq!(format!("{characters:?}"), "Characters { .. }");
    assert_eq!(format!("{:?}", typed('q')), "Typed { .. }");
}
