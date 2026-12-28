//! What `BuildCx::bind_enabled` costs a tap on the heap, and a dropped touch beside a held accent.

use super::*;
use crate::test_support::heap;
use framebind_core::{Dimension, LayoutStyle, Offsets, Position, Visual, memo};

/// What the tapped element's handlers are gated by.
#[derive(Clone, Copy, Debug)]
enum Gate {
    /// No `bind_enabled` call.
    None,
    /// A signal that starts with this value.
    Signal(bool),
    /// A memo of the signal and of a second input, which has to be above zero.
    Memo(bool),
}

/// One 200 × 200 dp element that counts its taps. Every rig makes the same signals and memo, so two
/// rigs differ only in the `bind_enabled` call.
struct TapRig {
    host: Host,
    taps: Rc<Cell<u32>>,
    /// The memo's second input.
    input: Signal<u32>,
    /// Event and frame time, ns.
    now: i64,
}

/// In px, inside the element.
const TAP_PX: (f32, f32) = (150.0, 150.0);
/// Far past a double tap's window.
const TAP_GAP_NS: i64 = 1_000_000_000;
/// Lets the timer slots and maps of the first taps grow.
const WARM_UP_TAPS: usize = 3;
const MEASURED_TAPS: usize = 3;
const TARGET_LABEL: &str = "Target";

fn tap_target_style() -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            top: Some(0.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(200.0),
        height: Dimension::Dp(200.0),
        ..LayoutStyle::default()
    }
}

fn tap_rig(gate: Gate) -> TapRig {
    let taps = Rc::new(Cell::new(0));
    let made: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let (t, m) = (Rc::clone(&taps), Rc::clone(&made));
    let config = AppConfig::new(move || {
        let open = signal(matches!(gate, Gate::Signal(true) | Gate::Memo(true)));
        let input = signal(1_u32);
        let both = memo(move || open.get() && input.get() > 0);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let target = cx.element();
            cx.bind_layout(target, tap_target_style);
            cx.bind_visual(target, || {
                Visual::default().background(framebind_core::Rgba(200, 200, 200, 255))
            });
            let t = Rc::clone(&t);
            cx.on_tap(target, move || t.set(t.get() + 1));
            // The keyboard can focus it and accessibility can click it.
            cx.bind_semantics(target, || framebind_core::Semantics {
                role: framebind_core::Role::Button,
                label: Some(TARGET_LABEL.to_owned()),
                ..framebind_core::Semantics::default()
            });
            match gate {
                Gate::None => {}
                Gate::Signal(_) => cx.bind_enabled(target, open),
                Gate::Memo(_) => cx.bind_enabled(target, both),
            }
            cx.set_children(root, &[target]);
            m.set(Some(input));
            root
        }
    });
    let (mut host, probe, _) = attached_with(config);
    draw(&mut host, &probe, 0);
    let input = made.get().expect("built");
    let mut rig = TapRig {
        host,
        taps,
        input,
        now: FRAME_NS,
    };
    for _ in 0..WARM_UP_TAPS {
        rig.tap();
        rig.settle();
    }
    rig
}

impl TapRig {
    fn tap(&mut self) {
        let (x, y) = TAP_PX;
        self.now += TAP_GAP_NS;
        self.host.touch(PointerSample::new(
            ACTION_DOWN,
            0,
            TOOL_TYPE_FINGER,
            x,
            y,
            self.now,
        ));
        self.host.touch(PointerSample::new(
            ACTION_UP,
            0,
            TOOL_TYPE_FINGER,
            x,
            y,
            self.now + 50_000_000,
        ));
    }

    fn settle(&mut self) {
        self.now += TAP_GAP_NS;
        for _ in 0..600 {
            self.now += FRAME_NS;
            if !self.host.frame(self.now) {
                return;
            }
        }
        panic!("the app never settled");
    }

    /// The heap operations of one tap's `Down` and `Up`. Checks that the tap ran when the gate is
    /// open.
    fn measured_tap(&mut self, runs: bool) -> u64 {
        let before = self.taps.get();
        let (ui, _) = heap::measure(|| self.tap());
        let ran = self.taps.get() - before;
        assert_eq!(ran, u32::from(runs), "the tap ran on the gated element");
        self.settle();
        ui
    }

    fn measured_taps(&mut self, runs: bool) -> Vec<u64> {
        (0..MEASURED_TAPS)
            .map(|_| self.measured_tap(runs))
            .collect()
    }

    /// The heap operations of [`MEASURED_TAPS`] activations, after as many unmeasured ones. Checks
    /// that each ran when the gate is open.
    fn measured_activations(&mut self, how: Activation, runs: bool) -> Vec<u64> {
        match how {
            Activation::Enter => {
                assert!(
                    self.host
                        .key(ime::KEYCODE_TAB, 0, '\t' as i32, false, false)
                        .handled,
                    "Tab focuses the element"
                );
            }
            Activation::AccessibilityClick => start_a11y(&mut self.host),
        }
        self.settle();
        for _ in 0..WARM_UP_TAPS {
            self.activate(how);
            self.settle();
        }
        (0..MEASURED_TAPS)
            .map(|_| {
                let before = self.taps.get();
                let (ui, _) = heap::measure(|| self.activate(how));
                let ran = self.taps.get() - before;
                assert_eq!(ran, u32::from(runs), "{how:?} ran on the gated element");
                self.settle();
                ui
            })
            .collect()
    }

    fn activate(&mut self, how: Activation) {
        match how {
            Activation::Enter => {
                self.host.key(ime::KEYCODE_ENTER, 0, 10, false, false);
            }
            Activation::AccessibilityClick => {
                let target = node_labelled(&self.host.core.app.accessibility_tree(), TARGET_LABEL);
                act(&mut self.host, Action::Click, target);
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Activation {
    Enter,
    AccessibilityClick,
}

/// A closed gate costs no more, as it runs less.
#[test]
fn a_gated_tap_costs_no_more_heap_than_an_ungated_one() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let ungated = tap_rig(Gate::None).measured_taps(true);
    let open = tap_rig(Gate::Signal(true)).measured_taps(true);
    let closed = tap_rig(Gate::Signal(false)).measured_taps(false);
    assert_eq!(
        open, ungated,
        "UI heap operations per tap: open gate, no gate"
    );
    for (closed, ungated) in closed.iter().zip(&ungated) {
        assert!(
            closed <= ungated,
            "UI heap operations per tap: closed gate {closed}, no gate {ungated}"
        );
    }
}

/// A memo allocates when it recomputes, so only taps after a read with no change since are pinned.
#[test]
fn a_memo_gated_tap_costs_no_more_heap_than_an_ungated_one() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let ungated = tap_rig(Gate::None).measured_taps(true);
    let mut rig = tap_rig(Gate::Memo(true));
    let unchanged = rig.measured_taps(true);
    // The memo recomputes in the next tap. Reported, not pinned.
    let input = rig.input;
    rig.host.core.app.update(|| input.set(2));
    let after_change = rig.measured_tap(true);
    assert_eq!(
        unchanged, ungated,
        "UI heap operations per tap: unchanged memo gate, no gate (the first tap after an \
         input changed: {after_change})"
    );
}

#[test]
fn a_closed_memo_gate_costs_a_tap_no_more_heap_than_no_gate() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    let ungated = tap_rig(Gate::None).measured_taps(true);
    let closed = tap_rig(Gate::Memo(false)).measured_taps(false);
    for (closed, ungated) in closed.iter().zip(&ungated) {
        assert!(
            closed <= ungated,
            "UI heap operations per tap: closed memo gate {closed}, no gate {ungated}"
        );
    }
}

#[test]
fn a_gated_key_or_accessibility_click_costs_no_more_heap_than_an_ungated_one() {
    let _serial = heap::exclusive();
    heap::mark(heap::Role::Ui);
    for how in [Activation::Enter, Activation::AccessibilityClick] {
        let ungated = tap_rig(Gate::None).measured_activations(how, true);
        let open = tap_rig(Gate::Signal(true)).measured_activations(how, true);
        let memo = tap_rig(Gate::Memo(true)).measured_activations(how, true);
        let closed = tap_rig(Gate::Signal(false)).measured_activations(how, false);
        assert_eq!(open, ungated, "{how:?}: open gate, no gate");
        assert_eq!(memo, ungated, "{how:?}: unchanged memo gate, no gate");
        for (closed, ungated) in closed.iter().zip(&ungated) {
            assert!(
                closed <= ungated,
                "{how:?}: closed gate {closed}, no gate {ungated}"
            );
        }
    }
}

fn flagged(host: &mut Host, action: i32, id: i32, flags: i32, at: (f32, f32)) -> bool {
    let sample = PointerSample::new(action, id, TOOL_TYPE_FINGER, at.0, at.1, 1);
    host.touch(sample.with_flags(flags))
}

const OBSCURED: i32 = framebind_host::host::touch_input::FLAG_WINDOW_IS_OBSCURED;

#[test]
fn an_obscured_down_keeps_a_held_accent() {
    let (mut host, _probe, buffer) = focused_field(false);
    assert!(host.ime_edit(ime::OP_COMMIT, Some(&utf16("ab")), 1, 0));
    press_acute(&mut host);
    assert_eq!(text_of(&mut host, buffer), "ab´");
    // A dropped touch moves neither the caret nor the focus, so the accent stays.
    flagged(&mut host, ACTION_DOWN, 0, OBSCURED, (1.0, 1.0));
    flagged(&mut host, ACTION_UP, 0, 0, (1.0, 1.0));
    assert_eq!(text_of(&mut host, buffer), "ab´");
    assert!(host.accents.dead.held().is_some());
}
