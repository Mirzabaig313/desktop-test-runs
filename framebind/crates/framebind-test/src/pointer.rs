//! Pointer and scroll input of [`TestApp`], with positions in dp.

use framebind_core::{
    DOUBLE_TAP_NS, LONG_PRESS_MS, PointerButton, PointerEvent, PointerKind, PointerPhase,
    ScrollInput, ScrollInputPhase,
};

use crate::app::{FRAME_NS, NS_PER_MS, TestApp};
use crate::finder::Finder;

/// How long a tap or a click stays down.
const TAP_HOLD_MS: u32 = 30;

/// From the first lift of a double tap to the second press, within [`DOUBLE_TAP_NS`].
const DOUBLE_TAP_GAP_MS: u32 = 100;

impl TestApp {
    /// Taps the middle of the one node the finder matches: down, 30 ms, up. The tap's handler runs
    /// at the lift. Draws no frame.
    ///
    /// If the last tap was less than [`DOUBLE_TAP_NS`] ago, the clock first moves past that time,
    /// so two taps never make a double tap. Use [`double_tap`](Self::double_tap) for one.
    ///
    /// # Panics
    ///
    /// As [`node`](Self::node), and when the node has no size on screen.
    pub fn tap(&mut self, find: &Finder) {
        let (x, y) = self.target(find);
        self.tap_at(x, y);
    }

    /// [`tap`](Self::tap) at a point in dp from the viewport's top left.
    pub fn tap_at(&mut self, x_dp: f32, y_dp: f32) {
        self.wait_out_double_tap();
        self.press_and_lift(x_dp, y_dp);
    }

    /// Taps the middle of the one node the finder matches twice, 100 ms apart.
    ///
    /// # Panics
    ///
    /// As [`tap`](Self::tap).
    pub fn double_tap(&mut self, find: &Finder) {
        let (x, y) = self.target(find);
        self.wait_out_double_tap();
        self.press_and_lift(x, y);
        self.advance_ms(DOUBLE_TAP_GAP_MS);
        self.press_and_lift(x, y);
    }

    /// Right-clicks the middle of the one node the finder matches: down, 30 ms, up. The handler of
    /// [`BuildCx::on_secondary_click_at`](framebind_core::BuildCx::on_secondary_click_at) runs at
    /// the lift. Draws no frame.
    ///
    /// # Panics
    ///
    /// As [`tap`](Self::tap).
    pub fn secondary_click(&mut self, find: &Finder) {
        let (x, y) = self.target(find);
        self.secondary_button(PointerPhase::Down, x, y);
        self.advance_ms(TAP_HOLD_MS);
        self.secondary_button(PointerPhase::Up, x, y);
    }

    /// Moves a mouse that is not pressed to a point in dp from the viewport's top left. The
    /// handlers of [`BuildCx::on_hover_change`](framebind_core::BuildCx::on_hover_change) run at
    /// once, and [`App::cursor`](framebind_core::App::cursor) answers for the new point. Draws no
    /// frame: call [`settle`](Self::settle) to see a hover fill.
    pub fn hover(&mut self, x_dp: f32, y_dp: f32) {
        self.app
            .hover(x_dp * self.scale, y_dp * self.scale, self.now_ns);
    }

    /// Moves the mouse out of the window. The element under it is told that the hover ended. Draws
    /// no frame.
    pub fn hover_end(&mut self) {
        self.app.hover_end();
    }

    /// Drags one finger from `from_dp` to `to_dp` in `steps` moves, drawing a frame after each,
    /// then lifts.
    ///
    /// # Panics
    ///
    /// When `steps` is 0.
    pub fn drag(&mut self, from_dp: (f32, f32), to_dp: (f32, f32), steps: u32) {
        assert!(steps > 0, "a drag needs at least one step");
        self.pointer(PointerPhase::Down, from_dp.0, from_dp.1);
        let (mut x, mut y) = from_dp;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            (x, y) = (
                from_dp.0 + (to_dp.0 - from_dp.0) * t,
                from_dp.1 + (to_dp.1 - from_dp.1) * t,
            );
            self.now_ns += FRAME_NS;
            self.pointer(PointerPhase::Move, x, y);
            self.draw();
        }
        self.pointer(PointerPhase::Up, x, y);
    }

    /// Presses the middle of the one node the finder matches, draws frames until the long press has
    /// fired, then lifts and draws one more.
    ///
    /// # Panics
    ///
    /// As [`tap`](Self::tap).
    pub fn long_press(&mut self, find: &Finder) {
        let (x, y) = self.target(find);
        let pressed_ns = self.now_ns;
        self.pointer(PointerPhase::Down, x, y);
        let held_ns = i64::from(LONG_PRESS_MS) * NS_PER_MS + FRAME_NS;
        while self.now_ns < pressed_ns + held_ns {
            self.frame();
        }
        self.pointer(PointerPhase::Up, x, y);
        self.frame();
    }

    /// Turns the mouse wheel by one notch at `at_dp` and draws a frame. The content moves by
    /// `delta_dp` (x, y): a negative y moves it up.
    ///
    /// The innermost scroll view under the point gets the step first and passes it outwards at its
    /// edge.
    pub fn wheel(&mut self, at_dp: (f32, f32), delta_dp: (f32, f32)) {
        self.scroll_input(ScrollInputPhase::Step, at_dp, delta_dp);
        self.frame();
    }

    /// Scrolls with two fingers on a trackpad at `at_dp`, by each of `deltas_dp` (x, y) in turn
    /// with a frame after each, then lets go at a speed of `release_dp` in dp/s.
    ///
    /// The first delta also picks the axis. A fling after the end runs in the frames that the test
    /// draws.
    ///
    /// # Panics
    ///
    /// When `deltas_dp` is empty.
    pub fn trackpad_scroll(
        &mut self,
        at_dp: (f32, f32),
        deltas_dp: &[(f32, f32)],
        release_dp: (f32, f32),
    ) {
        let Some(&first) = deltas_dp.first() else {
            panic!("a trackpad scroll needs at least one move");
        };
        self.scroll_input(ScrollInputPhase::Begin, at_dp, first);
        for &delta in deltas_dp {
            self.now_ns += FRAME_NS;
            self.scroll_input(ScrollInputPhase::Update, at_dp, delta);
            self.draw();
        }
        let velocity = [release_dp.0 * self.scale, release_dp.1 * self.scale];
        self.scroll_input(ScrollInputPhase::End { velocity }, at_dp, (0.0, 0.0));
    }

    fn scroll_input(&mut self, phase: ScrollInputPhase, at_dp: (f32, f32), delta_dp: (f32, f32)) {
        let s = self.scale;
        self.app.scroll_input(ScrollInput::new(
            at_dp.0 * s,
            at_dp.1 * s,
            delta_dp.0 * s,
            delta_dp.1 * s,
            self.now_ns,
            phase,
        ));
    }

    fn target(&mut self, find: &Finder) -> (f32, f32) {
        let node = self.node(find);
        let b = node.bounds_dp;
        assert!(
            b.x1 > b.x0 && b.y1 > b.y0,
            "the node with {} has no size on screen to touch",
            find.describe()
        );
        node.middle_dp()
    }

    fn wait_out_double_tap(&mut self) {
        if let Some(up_ns) = self.last_tap_up_ns {
            // The gesture arena's limit is inclusive.
            self.now_ns = self.now_ns.max(up_ns + DOUBLE_TAP_NS + 1);
        }
    }

    fn press_and_lift(&mut self, x_dp: f32, y_dp: f32) {
        self.pointer(PointerPhase::Down, x_dp, y_dp);
        self.advance_ms(TAP_HOLD_MS);
        self.pointer(PointerPhase::Up, x_dp, y_dp);
        self.last_tap_up_ns = Some(self.now_ns);
    }

    fn pointer(&mut self, phase: PointerPhase, x_dp: f32, y_dp: f32) {
        let event = self.pointer_event(phase, x_dp, y_dp);
        self.app.pointer(event);
    }

    fn secondary_button(&mut self, phase: PointerPhase, x_dp: f32, y_dp: f32) {
        let event = self
            .pointer_event(phase, x_dp, y_dp)
            .with_kind(PointerKind::Mouse)
            .with_button(PointerButton::Secondary);
        self.app.pointer(event);
    }

    fn pointer_event(&self, phase: PointerPhase, x_dp: f32, y_dp: f32) -> PointerEvent {
        let (x, y) = (x_dp * self.scale, y_dp * self.scale);
        PointerEvent::touch(phase, 0, x, y, self.now_ns)
    }
}
