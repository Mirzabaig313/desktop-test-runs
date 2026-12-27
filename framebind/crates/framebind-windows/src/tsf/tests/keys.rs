//! A key through the keystroke manager: only a served field's plain keys are offered, a key is
//! eaten only when both answers say so, and an eaten key's characters are dropped.

use std::cell::Cell;

use framebind_core::{InputKind, Modifiers};

use super::super::TsfFocus;
use super::super::keys::{eaten, offered};
use super::{config, typist};
use crate::input::keyboard::{KeyAnswer, KeyboardEvents};
use crate::messages::character::WM_CHAR;
use crate::messages::key::{WM_KEYDOWN, WM_KEYUP, key};
use crate::tsf_map::S_OK;

const WM_SYSKEYDOWN: u32 = 0x0104;
const S_FALSE: i32 = 1;
const E_FAIL: i32 = 0x8000_4005_u32.cast_signed();

const VK_A: usize = 0x41;
const VK_PACKET: usize = 0xE7;

#[test]
fn only_a_served_fields_plain_keys_are_offered() {
    let field = TsfFocus::Field { scope: 0 };
    assert_eq!(offered(WM_KEYDOWN, VK_A, field), Some(true));
    assert_eq!(offered(WM_KEYUP, VK_A, field), Some(false));
    assert_eq!(offered(WM_SYSKEYDOWN, VK_A, field), None, "a system key");
    assert_eq!(offered(WM_CHAR, VK_A, field), None);
    assert_eq!(
        offered(WM_KEYDOWN, VK_A, TsfFocus::Secret),
        None,
        "a secret"
    );
    assert_eq!(offered(WM_KEYDOWN, VK_A, TsfFocus::Nothing), None);
}

#[test]
fn a_character_a_program_sent_is_not_offered() {
    let field = TsfFocus::Field { scope: 0 };
    assert_eq!(
        offered(WM_KEYDOWN, VK_PACKET, field),
        None,
        "an autofill's character"
    );
    assert_eq!(offered(WM_KEYUP, VK_PACKET, field), None);
}

#[test]
fn a_key_is_eaten_when_both_answers_say_so() {
    assert!(eaten((S_OK, true), || (S_OK, true)));
    assert!(!eaten((S_OK, true), || (S_OK, false)));
    assert!(!eaten((S_OK, true), || (E_FAIL, true)));
    assert!(!eaten((S_FALSE, true), || (S_OK, true)), "no text service");
}

#[test]
fn the_key_is_handed_over_only_after_the_test() {
    let asked = Cell::new(false);
    let act = || {
        asked.set(true);
        (S_OK, true)
    };
    assert!(!eaten((S_OK, false), act));
    assert!(!asked.get(), "a key no service eats is not handed over");
    assert!(!eaten((E_FAIL, true), || panic!(
        "asked after a failed test"
    )));
}

#[test]
fn an_eaten_keys_characters_are_dropped() {
    let mut typist = typist(config(InputKind::Text), "");
    typist.focus_first();
    let press = key(WM_KEYDOWN, VK_A, 1 | 0x1E << 16).expect("a key message");
    let driver = &mut typist.fixture.driver;
    assert!(driver.eaten(press).taken);
    let now_ns = typist.now_ns;
    let typed = driver.character(WM_CHAR, usize::from(b'a'), 1, Modifiers::default(), now_ns);
    assert_eq!(
        typed.map(|answer: KeyAnswer| answer.taken),
        Some(true),
        "stopped"
    );
    assert_eq!(typist.first_text(), "", "nothing typed");
    let release = key(WM_KEYUP, VK_A, 1 | 0x1E << 16).expect("a key message");
    let driver = &mut typist.fixture.driver;
    assert!(driver.eaten(release).taken);
    let typed = driver.character(WM_CHAR, usize::from(b'b'), 1, Modifiers::default(), now_ns);
    assert_eq!(typed.map(|answer| answer.taken), Some(true));
    assert_eq!(
        typist.first_text(),
        "b",
        "after the release the characters type again"
    );
}
