//! The keyboard over recorded sequences of events: what each key, repeat and dead key becomes,
//! and that nothing of it stays when it ends.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::KeyCode;
use framebind_host::testing::heap;

use super::fake::*;
use super::pending::{MAX_WAITING_BYTES, MAX_WAITING_KEYS};
use super::*;

mod keys;
mod repeat;

/// A step, owned, with the typed character in the clear: for the tests alone.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Step {
    Key(Key),
    Repeat(Key),
    Show(String),
    Type(String),
    Keep,
}

const SHOWN: Typing = Typing {
    in_field: true,
    repeats: true,
};

/// The keyboard with the fake layout and table, focused, at 40 repeats a second after 400 ms.
pub(super) struct Keyboard {
    pub(super) state: KeyboardState,
    pub(super) masks: SharedMasks,
    table: Rc<RefCell<FakeTable>>,
    pub(super) typing: Typing,
    events: Vec<KeyEvent>,
}

pub(super) fn keyboard() -> Keyboard {
    let layout = FakeLayout::default();
    let table: Rc<RefCell<FakeTable>> = Rc::default();
    let mut keyboard = Keyboard {
        state: KeyboardState::default(),
        masks: Rc::clone(&layout.masks),
        table: Rc::clone(&table),
        typing: SHOWN,
        events: Vec::new(),
    };
    keyboard.state.set_layout(Box::new(layout), &mut |_| ());
    keyboard.state.set_compose(Box::new(FakeCompose(table)));
    keyboard.send(KeyboardSignal::RepeatInfo {
        rate: 40,
        delay_ms: 400,
    });
    keyboard.send(KeyboardSignal::Enter);
    keyboard
}

impl Keyboard {
    fn record<R>(
        &mut self,
        call: impl FnOnce(&mut KeyboardState, &mut dyn FnMut(KeyStep<'_>)) -> R,
    ) -> Vec<Step> {
        let mut steps = Vec::new();
        let events = &mut self.events;
        call(&mut self.state, &mut |step| {
            steps.push(match step {
                KeyStep::Key(event) => {
                    events.push(event);
                    if event.repeat {
                        Step::Repeat(event.key)
                    } else {
                        Step::Key(event.key)
                    }
                }
                KeyStep::Show(text) => Step::Show(text.to_owned()),
                KeyStep::Type(text) => Step::Type(text.to_owned()),
                KeyStep::Keep => Step::Keep,
            });
        });
        steps
    }

    pub(super) fn send(&mut self, signal: KeyboardSignal) -> Vec<Step> {
        let typing = self.typing;
        self.record(|state, mut emit| state.event(signal, typing, &mut emit))
    }

    pub(super) fn down(&mut self, code: u32) -> Vec<Step> {
        self.send(KeyboardSignal::Key {
            code,
            state: KEY_PRESSED,
        })
    }

    pub(super) fn up(&mut self, code: u32) -> Vec<Step> {
        self.send(KeyboardSignal::Key {
            code,
            state: KEY_RELEASED,
        })
    }

    /// A press and its release.
    pub(super) fn tap(&mut self, code: u32) -> Vec<Step> {
        let steps = self.down(code);
        assert_eq!(self.up(code), [], "a release makes no step");
        steps
    }

    pub(super) fn hold(&mut self, depressed: u32) {
        let masks = ModifierMasks {
            depressed,
            ..ModifierMasks::default()
        };
        assert_eq!(self.send(KeyboardSignal::Modifiers(masks)), []);
    }

    /// The timer fires.
    pub(super) fn fire(&mut self) -> Vec<Step> {
        self.record(|state, mut emit| state.repeat(false, &mut emit))
    }

    /// The timer fires after the focus moved to another element.
    pub(super) fn fire_moved(&mut self) -> Vec<Step> {
        self.record(|state, mut emit| state.repeat(true, &mut emit))
    }

    /// The last event the app got.
    pub(super) fn event(&self) -> KeyEvent {
        *self.events.last().expect("a key reached the app")
    }

    /// Whether nothing of what waited is left, here or in the table.
    fn is_wiped(&self) -> bool {
        self.state.waiting.bytes() == [0; MAX_WAITING_BYTES]
            && self.state.waiting.text().is_empty()
            && self.table.borrow().sequence.is_empty()
    }
}

pub(super) fn typed(c: char) -> Step {
    Step::Key(Key::Char(c))
}

fn shown(text: &str) -> Step {
    Step::Show(text.into())
}

fn types(text: &str) -> Step {
    Step::Type(text.into())
}

#[test]
fn a_letter_is_a_character() {
    let mut keyboard = keyboard();
    assert_eq!(keyboard.tap(CODE_A), [typed('a')]);
    let event = keyboard.event();
    assert_eq!(event.modifiers, Modifiers::default());
    assert!(!event.repeat && !event.soft);
    keyboard.hold(SHIFT);
    assert_eq!(keyboard.tap(CODE_A), [typed('A')]);
    assert!(keyboard.event().modifiers.shift);
}

#[test]
fn the_evdev_code_reaches_the_event() {
    let mut keyboard = keyboard();
    for (code, place) in [
        (CODE_A, KeyCode::A),
        (CODE_ENTER, KeyCode::ENTER),
        (CODE_F5, KeyCode::F5),
    ] {
        keyboard.tap(code);
        assert_eq!(keyboard.event().code.usage(), place.usage());
    }
}

#[test]
fn a_key_needs_an_enter() {
    let mut keyboard = keyboard();
    assert_eq!(keyboard.send(KeyboardSignal::Leave), []);
    assert_eq!(keyboard.tap(CODE_A), []);
    keyboard.send(KeyboardSignal::Enter);
    assert_eq!(keyboard.tap(CODE_A), [typed('a')]);
}

#[test]
fn an_unknown_state_or_code_does_nothing() {
    let mut keyboard = keyboard();
    for state in [2, 3, u32::MAX] {
        let signal = KeyboardSignal::Key {
            code: CODE_A,
            state,
        };
        assert_eq!(keyboard.send(signal), [], "{state}");
    }
    for code in [0, 9_999, u32::MAX] {
        assert_eq!(keyboard.tap(code), []);
    }
    assert!(!keyboard.state.is_repeating());
}

#[test]
fn no_keymap_types_nothing() {
    let mut keyboard = keyboard();
    keyboard.state.layout = None;
    assert_eq!(keyboard.tap(CODE_A), []);
}

#[test]
fn a_new_keymap_keeps_the_modifiers() {
    let mut keyboard = keyboard();
    keyboard.hold(SHIFT);
    keyboard.down(CODE_A);
    let next = FakeLayout::default();
    let masks = Rc::clone(&next.masks);
    keyboard.record(|state, mut emit| state.set_layout(Box::new(next), &mut emit));
    assert!(masks.get().depressed == SHIFT);
    assert!(!keyboard.state.is_repeating(), "a key of the old keymap");
    assert_eq!(keyboard.tap(CODE_A), [typed('A')]);
}

#[test]
fn a_leave_lets_the_modifiers_go() {
    let mut keyboard = keyboard();
    keyboard.hold(CONTROL);
    keyboard.send(KeyboardSignal::Leave);
    assert!(keyboard.masks.get() == ModifierMasks::default());
    keyboard.send(KeyboardSignal::Enter);
    assert_eq!(keyboard.tap(CODE_C), [typed('c')]);
    assert!(!keyboard.event().modifiers.ctrl);
}

#[test]
fn a_dead_key_and_a_letter_compose() {
    let mut keyboard = keyboard();
    assert_eq!(keyboard.tap(CODE_ACUTE), [shown("´")]);
    assert!(keyboard.state.is_waiting());
    assert!(!keyboard.state.is_repeating(), "a key that waits");
    assert_eq!(keyboard.tap(CODE_E), [types("é")]);
    assert!(!keyboard.state.is_waiting() && keyboard.is_wiped());
    assert_eq!(keyboard.tap(CODE_E), [typed('e')]);
}

#[test]
fn a_dead_key_goes_through_shift() {
    let mut keyboard = keyboard();
    keyboard.tap(CODE_ACUTE);
    keyboard.hold(SHIFT);
    assert_eq!(keyboard.tap(CODE_SHIFT), [], "Shift ends nothing");
    assert!(keyboard.state.is_waiting());
}

#[test]
fn a_dead_key_that_joins_nothing_stays() {
    let mut keyboard = keyboard();
    keyboard.tap(CODE_ACUTE);
    assert_eq!(keyboard.down(CODE_X), [types("´"), typed('x')]);
    assert!(keyboard.is_wiped());
    assert!(
        keyboard.state.is_repeating(),
        "the letter is a key of its own"
    );
    // A second dead key waits in turn.
    keyboard.tap(CODE_ACUTE);
    assert_eq!(keyboard.tap(CODE_CIRCUMFLEX), [types("´"), shown("^")]);
    assert_eq!(keyboard.tap(CODE_E), [types("ê")]);
}

#[test]
fn enter_and_tab_leave_a_dead_key_typed() {
    for (code, key) in [(CODE_ENTER, Key::Enter), (CODE_TAB, Key::Tab)] {
        let mut keyboard = keyboard();
        keyboard.tap(CODE_ACUTE);
        assert_eq!(keyboard.tap(code), [types("´"), Step::Key(key)]);
        assert!(!keyboard.state.is_waiting() && keyboard.is_wiped());
    }
}

#[test]
fn backspace_takes_a_dead_key_back() {
    let mut keyboard = keyboard();
    keyboard.tap(CODE_ACUTE);
    assert_eq!(keyboard.tap(CODE_BACKSPACE), [shown("")]);
    assert!(!keyboard.state.is_waiting() && keyboard.is_wiped());
    assert_eq!(keyboard.tap(CODE_BACKSPACE), [Step::Key(Key::Backspace)]);
}

#[test]
fn a_shortcut_ends_a_dead_key() {
    for mask in [CONTROL, ALT, LOGO] {
        let mut keyboard = keyboard();
        keyboard.tap(CODE_ACUTE);
        assert_eq!(keyboard.tap(CODE_CONTROL), []);
        assert!(keyboard.state.is_waiting(), "the modifier alone ends none");
        keyboard.hold(mask);
        assert_eq!(keyboard.tap(CODE_E), [types("´"), typed('e')]);
        assert!(keyboard.is_wiped());
        // And starts none.
        assert_eq!(keyboard.tap(CODE_ACUTE), []);
        assert!(!keyboard.state.is_waiting());
    }
}

#[test]
fn the_compose_key_waits_for_two_keys() {
    let mut keyboard = keyboard();
    assert_eq!(keyboard.tap(CODE_MULTI), [], "it has no text to show");
    assert!(keyboard.state.is_waiting());
    assert_eq!(keyboard.tap(CODE_A), [shown("a")]);
    assert_eq!(keyboard.tap(CODE_E), [types("æ")]);
    // Taken back with nothing shown.
    keyboard.tap(CODE_MULTI);
    assert_eq!(keyboard.tap(CODE_BACKSPACE), []);
    assert!(!keyboard.state.is_waiting());
}

#[test]
fn a_dead_key_needs_a_field() {
    let mut keyboard = keyboard();
    keyboard.typing.in_field = false;
    assert_eq!(keyboard.tap(CODE_ACUTE), []);
    assert!(!keyboard.state.is_waiting());
    assert_eq!(keyboard.tap(CODE_E), [typed('e')]);
}

#[test]
fn no_compose_table_leaves_the_letters() {
    let mut keyboard = keyboard();
    keyboard.state.compose = None;
    assert_eq!(keyboard.tap(CODE_ACUTE), []);
    assert_eq!(keyboard.tap(CODE_E), [typed('e')]);
}

#[test]
fn every_way_out_ends_a_dead_key() {
    for way_out in [
        |keyboard: &mut Keyboard| keyboard.send(KeyboardSignal::Leave),
        |keyboard: &mut Keyboard| keyboard.send(KeyboardSignal::Enter),
        |keyboard: &mut Keyboard| keyboard.record(|state, mut emit| state.end(&mut emit)),
        |keyboard: &mut Keyboard| keyboard.record(|state, mut emit| state.end_waiting(&mut emit)),
        |keyboard: &mut Keyboard| {
            let next = Box::new(FakeLayout::default());
            keyboard.record(|state, mut emit| state.set_layout(next, &mut emit))
        },
    ] {
        let mut keyboard = keyboard();
        keyboard.tap(CODE_ACUTE);
        assert!(!keyboard.is_wiped());
        assert_eq!(way_out(&mut keyboard), [Step::Keep]);
        assert!(!keyboard.state.is_waiting() && keyboard.is_wiped());
        assert_eq!(way_out(&mut keyboard), [], "once");
    }
}

#[test]
fn a_bad_composed_text_types_nothing() {
    for (custom, types_it) in [
        (b"abc".to_vec(), true),
        (vec![b'a'; MAX_COMPOSED_BYTES], true),
        (vec![b'a'; MAX_COMPOSED_BYTES + 1], false),
        (vec![b'a'; 4 * MAX_COMPOSED_BYTES], false),
        (vec![0xC3], false),
        (b"a\nb".to_vec(), false),
        (Vec::new(), false),
    ] {
        let mut keyboard = keyboard();
        keyboard.table.borrow_mut().custom.clone_from(&custom);
        keyboard.tap(CODE_MULTI);
        let expected = if types_it {
            vec![types(&String::from_utf8(custom).expect("ASCII"))]
        } else {
            Vec::new()
        };
        assert_eq!(keyboard.tap(CODE_X), expected);
        assert!(!keyboard.state.is_waiting() && keyboard.is_wiped());
    }
}

#[test]
fn the_library_answers_are_read_as_numbers() {
    let accepted = COMPOSE_FEED_ACCEPTED;
    for (result, status, fed) in [
        (accepted, COMPOSE_NOTHING, Fed::Nothing),
        (accepted, COMPOSE_COMPOSING, Fed::Waiting),
        (accepted, COMPOSE_COMPOSED, Fed::Composed),
        (accepted, COMPOSE_CANCELLED, Fed::Cancelled),
        (COMPOSE_FEED_IGNORED, COMPOSE_COMPOSED, Fed::Ignored),
        // Numbers a later header could add.
        (2, COMPOSE_COMPOSED, Fed::Ignored),
        (u32::MAX, COMPOSE_NOTHING, Fed::Ignored),
        (accepted, 4, Fed::Cancelled),
        (accepted, u32::MAX, Fed::Cancelled),
    ] {
        assert_eq!(Fed::of(result, status), fed, "{result} {status}");
    }
}

/// A sequence the library answers with an unknown status ends, and the key is one of its own.
#[test]
fn an_unknown_status_leaves_no_wait() {
    struct Unknown;
    impl ComposeKeys for Unknown {
        fn feed(&mut self, _: u32) -> Fed {
            Fed::of(COMPOSE_FEED_ACCEPTED, 9)
        }
        fn text(&self, _: &mut [u8]) -> usize {
            0
        }
        fn reset(&mut self) {}
    }
    let mut keyboard = keyboard();
    keyboard.state.set_compose(Box::new(Unknown));
    assert_eq!(keyboard.tap(CODE_ACUTE), []);
    assert!(!keyboard.state.is_waiting());
    assert_eq!(keyboard.tap(CODE_E), [typed('e')]);
}

#[test]
fn what_waits_is_bounded() {
    let mut waiting = Waiting::default();
    for _ in 0..MAX_WAITING_KEYS {
        assert!(waiting.push(Some('𝄞')), "four bytes each");
    }
    assert!(!waiting.push(Some('a')));
    assert_eq!(waiting.text().chars().count(), MAX_WAITING_KEYS);
    assert!(waiting.push(None), "a key with no text takes no room");
}

#[test]
fn no_debug_shows_a_key() {
    let masks = ModifierMasks {
        depressed: 7,
        ..ModifierMasks::default()
    };
    let event = KeyEvent::new(Key::Char('q'), Modifiers::default()).with_code(KeyCode::Q);
    let printed = [
        format!("{:?}", KeyboardSignal::Key { code: 16, state: 1 }),
        format!("{:?}", KeyboardSignal::Modifiers(masks)),
        format!("{:?}", KeyStep::Key(event)),
        format!("{:?}", KeyStep::Show("q")),
        format!("{:?}", KeyStep::Type("q")),
    ];
    assert_eq!(
        printed,
        ["Key(_)", "Modifiers(_)", "Key(_)", "Show(_)", "Type(_)"]
    );
}

#[test]
fn the_decoder_makes_no_heap_operation() {
    let mut state = keyboard().state;
    // Every kind of event but a dead key: the fake table keeps a list.
    state.compose = None;
    let masks = ModifierMasks::default();
    let key = |code, state| KeyboardSignal::Key { code, state };
    let _serial = heap::exclusive();
    let mut steps = 0;
    let ops = heap::ops_here(|| {
        let emit = &mut |_: KeyStep<'_>| steps += 1;
        for signal in [
            KeyboardSignal::Enter,
            KeyboardSignal::RepeatInfo {
                rate: 25,
                delay_ms: 600,
            },
            KeyboardSignal::Modifiers(masks),
            key(CODE_RIGHT, KEY_PRESSED),
        ] {
            state.event(signal, SHOWN, emit);
        }
        state.repeat(false, emit);
        state.event(key(CODE_RIGHT, KEY_RELEASED), SHOWN, emit);
        state.event(KeyboardSignal::Leave, SHOWN, emit);
    });
    assert_eq!((steps, ops), (2, 0));
}
