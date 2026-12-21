//! The Windows input over the gallery's driver: a kept half of a character does not join what is
//! typed after the focus moved, and the steps after each call make no heap operation.

use framebind_core::{Key, KeyEvent, Modifiers};
use framebind_host::driver::ShellInput;
use framebind_host::driver::testing::FRAME_NS;
use framebind_host::testing::heap;

use crate::keys::route::KeyStep;
use crate::messages::character::WM_CHAR;
use crate::test_support::gallery;

/// A face with tears of joy, U+1F602, as its two halves.
const HIGH: usize = 0xD83D;
const LOW: usize = 0xDE02;

fn typed(input: &mut super::WindowsInput, unit: usize) -> Option<KeyStep> {
    input
        .keys
        .character(WM_CHAR, unit, 1, Modifiers::default(), false)
}

#[test]
fn both_halves_make_one_character() {
    let mut fixture = gallery();
    let input = &mut fixture.driver.shell_input;
    assert_eq!(typed(input, HIGH), Some(KeyStep::Stop));
    fixture.driver.input(false, FRAME_NS * 300);
    let joined = typed(&mut fixture.driver.shell_input, LOW);
    let Some(KeyStep::App(event)) = joined else {
        panic!("one character: {joined:?}");
    };
    assert_eq!(event.key, Key::Char('\u{1F602}'));
}

#[test]
fn a_kept_half_is_forgotten_when_the_focus_moves() {
    let mut fixture = gallery();
    assert_eq!(
        typed(&mut fixture.driver.shell_input, HIGH),
        Some(KeyStep::Stop)
    );
    let tab = KeyEvent::new(Key::Tab, Modifiers::default());
    assert!(fixture.driver.core.key_event(tab), "the focus moves");
    fixture.driver.input(true, FRAME_NS * 300);
    assert_eq!(
        typed(&mut fixture.driver.shell_input, LOW),
        Some(KeyStep::PassOn),
        "a lone second half"
    );
}

#[test]
fn ending_the_input_forgets_a_kept_half() {
    let mut fixture = gallery();
    assert_eq!(
        typed(&mut fixture.driver.shell_input, HIGH),
        Some(KeyStep::Stop)
    );
    fixture.driver.end_input();
    assert_eq!(
        typed(&mut fixture.driver.shell_input, LOW),
        Some(KeyStep::PassOn)
    );
}

#[test]
fn no_key_repeats_on_a_timer() {
    let fixture = gallery();
    assert!(!fixture.driver.shell_input.is_repeating());
    assert!(fixture.driver.is_at_rest());
}

#[test]
fn a_steady_tick_makes_no_heap_operation() {
    let mut fixture = gallery();
    let _serial = heap::exclusive();
    fixture.driver.input(true, FRAME_NS * 300);
    let ops = heap::ops_here(|| {
        fixture.driver.tick(FRAME_NS * 301);
    });
    assert_eq!(ops, 0, "a tick and the steps after it");
}

#[test]
fn the_steps_after_a_call_make_no_heap_operation() {
    let mut fixture = gallery();
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| {
        fixture.driver.input(false, FRAME_NS * 300);
        fixture.driver.end_input();
    });
    assert_eq!(ops, 0);
}
