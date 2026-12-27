//! The repeat of a held key: when its timer runs, how fast, and every way it ends.

use framebind_core::{Key, Modifiers};

use super::super::fake::*;
use super::super::repeat::*;
use super::super::{KeyboardSignal, ModifierMasks};
use super::{Keyboard, Step, keyboard, typed};
use crate::event_loop::TimerSetting;

const fn fires_after(ms: i64) -> Option<TimerSetting> {
    Some(TimerSetting::after_ns(ms * 1_000_000))
}

fn pace(keyboard: &mut Keyboard, rate: i32, delay_ms: i32) {
    keyboard.send(KeyboardSignal::RepeatInfo { rate, delay_ms });
}

/// A keyboard with `a` held down, its timer set.
fn holding() -> Keyboard {
    let mut keyboard = keyboard();
    keyboard.down(CODE_A);
    assert_eq!(keyboard.state.take_timer_change(), fires_after(400));
    keyboard
}

/// Nothing repeats: the timer was cancelled, and one that fires all the same does nothing.
#[track_caller]
fn assert_ended(keyboard: &mut Keyboard) {
    assert!(!keyboard.state.is_repeating());
    assert_eq!(
        keyboard.state.take_timer_change(),
        Some(TimerSetting::Cancel)
    );
    assert_eq!(keyboard.fire(), []);
    assert_eq!(keyboard.state.take_timer_change(), None);
    assert!(keyboard.state.repeat.is_wiped());
}

#[test]
fn repeat_runs_only_while_a_key_is_held() {
    let mut keyboard = keyboard();
    assert_eq!(keyboard.state.take_timer_change(), None, "at rest");
    keyboard.down(CODE_A);
    assert_eq!(keyboard.state.take_timer_change(), fires_after(400));
    assert_eq!(keyboard.state.take_timer_change(), None, "told once");
    for _ in 0..3 {
        assert_eq!(keyboard.fire(), [Step::Repeat(Key::Char('a'))]);
        assert_eq!(keyboard.state.take_timer_change(), fires_after(25));
    }
    assert!(keyboard.event().repeat);
    keyboard.up(CODE_A);
    assert_ended(&mut keyboard);
}

#[test]
fn another_key_ends_the_repeat() {
    let mut keyboard = holding();
    keyboard.down(CODE_SHIFT);
    assert_ended(&mut keyboard);
    // A key that repeats takes over, and the first one's release changes nothing.
    let mut keyboard = holding();
    keyboard.down(CODE_X);
    assert_eq!(keyboard.state.take_timer_change(), fires_after(400));
    keyboard.up(CODE_A);
    assert_eq!(keyboard.state.take_timer_change(), None);
    assert_eq!(keyboard.fire(), [Step::Repeat(Key::Char('x'))]);
    // Also a key the keymap does not know.
    let mut keyboard = holding();
    keyboard.down(u32::MAX);
    assert_ended(&mut keyboard);
}

#[test]
fn a_leave_ends_the_repeat() {
    let mut keyboard = holding();
    keyboard.send(KeyboardSignal::Leave);
    assert_ended(&mut keyboard);
}

#[test]
fn an_enter_ends_the_repeat() {
    let mut keyboard = holding();
    keyboard.send(KeyboardSignal::Enter);
    assert_ended(&mut keyboard);
}

#[test]
fn an_end_of_input_ends_the_repeat() {
    let mut keyboard = holding();
    keyboard.record(|state, mut emit| state.end(&mut emit));
    assert_ended(&mut keyboard);
    assert_eq!(keyboard.up(CODE_A), [], "its release goes nowhere");
    assert_eq!(keyboard.tap(CODE_X), [typed('x')], "the focus stays");
}

#[test]
fn a_rate_of_zero_ends_the_repeat() {
    let mut keyboard = holding();
    pace(&mut keyboard, 0, 400);
    assert_ended(&mut keyboard);
    keyboard.down(CODE_A);
    assert!(!keyboard.state.is_repeating());
}

#[test]
fn the_pace_is_held_to_its_limits() {
    for (rate, delay_ms, first_ms, period_ns) in [
        (40, 400, 400, 25_000_000),
        (30, 660, 660, 33_333_333),
        (i32::MAX, 0, MIN_REPEAT_DELAY_MS, 10_000_000),
        (MAX_REPEATS_PER_SECOND + 1, 99, 100, 10_000_000),
        (1, i32::MAX, MAX_REPEAT_DELAY_MS, 1_000_000_000),
    ] {
        let mut keyboard = keyboard();
        pace(&mut keyboard, rate, delay_ms);
        keyboard.down(CODE_A);
        let change = keyboard.state.take_timer_change();
        assert_eq!(change, fires_after(i64::from(first_ms)), "{rate}");
        keyboard.fire();
        let period = Some(TimerSetting::after_ns(period_ns));
        assert_eq!(keyboard.state.take_timer_change(), period, "{rate}");
    }
}

#[test]
fn a_negative_pace_changes_nothing() {
    for (rate, delay_ms) in [(-1, 400), (40, -1), (i32::MIN, i32::MIN), (0, -1)] {
        let mut keyboard = holding();
        pace(&mut keyboard, rate, delay_ms);
        assert!(keyboard.state.is_repeating());
        keyboard.fire();
        assert_eq!(keyboard.state.take_timer_change(), fires_after(25));
    }
}

#[test]
fn no_pace_means_no_repeat() {
    let mut keyboard = keyboard();
    keyboard.state.repeat = Repeat::default();
    assert_eq!(keyboard.down(CODE_A), [typed('a')]);
    assert!(!keyboard.state.is_repeating());
}

#[test]
fn a_repeat_reads_the_modifiers_again() {
    let mut keyboard = holding();
    keyboard.hold(SHIFT);
    assert_eq!(keyboard.fire(), [Step::Repeat(Key::Char('A'))]);
    // Held with nothing the app has a use for, the key stops.
    keyboard.send(KeyboardSignal::Modifiers(ModifierMasks::default()));
    keyboard.state.layout = None;
    keyboard.state.take_timer_change();
    keyboard.fire();
    assert_ended(&mut keyboard);
}

#[test]
fn a_modifier_key_does_not_repeat() {
    let mut keyboard = keyboard();
    for code in [CODE_SHIFT, CODE_CONTROL, CODE_ALT, CODE_ALT_GR] {
        keyboard.down(code);
        assert!(!keyboard.state.is_repeating());
    }
    assert_eq!(keyboard.state.take_timer_change(), None);
}

#[test]
fn a_hidden_window_repeats_nothing() {
    let mut keyboard = keyboard();
    keyboard.typing.repeats = false;
    assert_eq!(keyboard.down(CODE_A), [typed('a')]);
    assert!(!keyboard.state.is_repeating());
}

#[test]
fn a_composed_letter_does_not_repeat() {
    let mut keyboard = keyboard();
    keyboard.tap(CODE_ACUTE);
    keyboard.down(CODE_E);
    assert_eq!(
        keyboard.state.take_timer_change(),
        None,
        "the composed letter"
    );
    assert_eq!(keyboard.fire(), []);
}

#[test]
fn a_held_shortcut_repeats() {
    let mut keyboard = keyboard();
    keyboard.hold(CONTROL);
    keyboard.down(CODE_V);
    assert_eq!(keyboard.fire(), [Step::Repeat(Key::Char('v'))]);
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    assert_eq!(keyboard.event().modifiers, ctrl);
}

#[test]
fn a_moved_focus_ends_a_typing_repeat() {
    for code in [
        CODE_A,
        CODE_SPACE,
        CODE_ENTER,
        CODE_BACKSPACE,
        CODE_DELETE,
        CODE_INSERT,
    ] {
        let mut keyboard = keyboard();
        keyboard.down(code);
        keyboard.state.take_timer_change();
        assert_eq!(keyboard.fire_moved(), [], "{code}");
        assert_ended(&mut keyboard);
    }
}

#[test]
fn a_moved_focus_keeps_a_moving_repeat() {
    for (code, key) in [(CODE_TAB, Key::Tab), (CODE_RIGHT, Key::Right)] {
        let mut keyboard = keyboard();
        keyboard.down(code);
        keyboard.state.take_timer_change();
        assert_eq!(keyboard.fire_moved(), [Step::Repeat(key)]);
        assert_eq!(keyboard.state.take_timer_change(), fires_after(25));
    }
}
