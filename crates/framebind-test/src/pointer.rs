//! `TestApp`'s pointer input: one finger or a mouse's secondary button, positions in dp, times
//! from the fake clock, the hover of a mouse that is not pressed, and the wheel and trackpad
//! scrolling that is not pointer input.

use framebind_core::{
    DOUBLE_TAP_NS, LONG_PRESS_MS, PointerButton, PointerEvent, PointerKind, PointerPhase,
    ScrollInput, ScrollInputPhase,
};

use crate::app::{FRAME_NS, NS_PER_MS, TestApp};
use crate::finder::Finder;

/// How long a tap's finger rests on the screen, and a click's button stays down, in ms.
const TAP_HOLD_MS: u32 = 30;

/// The time from a double tap's first `Up` to its second `Down`, in ms: inside the double-tap
/// time ([`DOUBLE_TAP_NS`]).
const DOUBLE_TAP_GAP_MS: u32 = 100;

impl TestApp {
    /// Taps the middle of the one node the finder matches: the finger goes down, rests 30 ms and
    /// lifts, and the tap's handler runs at the lift. It draws no frame.
    ///
    /// When the previous tap lifted less than [`DOUBLE_TAP_NS`] ago, the clock first moves past
    /// that time, so two taps on an element with a double-tap handler stay two taps; use
    /// [`double_tap`](Self::double_tap) for a double tap.
    ///
    /// # Panics
    ///
    /// As [`node`](Self::node), and when the node has no size on screen.
    pub fn tap(&mut self, find: &Finder) {
        let (x, y) = self.target(find);
        self.tap_at(x, y);
    }

    /// [`tap`](Self::tap) at a point, in dp from the viewport's top left.
    pub fn tap_at(&mut self, x_dp: f32, y_dp: f32) {
        self.wait_out_double_tap();
        self.press_and_lift(x_dp, y_dp);
    }

    /// Two taps at the middle of the one node the finder matches, the second 100 ms after the
    /// first lifted. An element with a double-tap handler gets it on the second tap.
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

    /// Right-clicks the middle of the one node the finder matches: the mouse's secondary button
    /// goes down, stays down 30 ms and lifts, and the handler of
    /// [`BuildCx::on_secondary_click_at`](framebind_core::BuildCx::on_secondary_click_at) runs at the
    /// lift. It draws no frame.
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

    /// Moves a mouse pointer that is not pressed to a point, in dp from the viewport's top left:
    /// [`App::hover`](framebind_core::App::hover) at the clock. The handler of
    /// [`BuildCx::on_hover_change`](framebind_core::BuildCx::on_hover_change) runs in it for an
    /// element the pointer comes over or leaves, and
    /// [`App::cursor`](framebind_core::App::cursor) then answers for the point. It draws no frame:
    /// a hover fill is drawn by the frames that follow ([`settle`](Self::settle) goes to its end).
    pub fn hover(&mut self, x_dp: f32, y_dp: f32) {
        self.app
            .hover(x_dp * self.scale, y_dp * self.scale, self.now_ns);
    }

    /// The mouse pointer leaves the window: [`App::hover_end`](framebind_core::App::hover_end). The
    /// element under it gets its leave, and it draws no frame.
    pub fn hover_end(&mut self) {
        self.app.hover_end();
    }

    /// Moves one finger from `from_dp` to `to_dp` (dp) in `steps` moves, one frame apart, with a frame
    /// drawn after each, then lifts. A pan sees its start, its updates and its end.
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

    /// Presses the middle of the one node the finder matches and holds it until a long press
    /// has fired, drawing frames meanwhile (the long press is a timer that fires from a frame),
    /// then lifts and draws one frame.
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

    /// One wheel notch at `at_dp` (dp from the viewport's top left), moving the content by
    /// `delta_dp` (dp, x then y; a negative y moves it up, as a drag upwards does): one
    /// [`ScrollInputPhase::Step`], then a frame. The handler of the innermost scroll view under the
    /// point gets it; a view at its edge passes it outwards.
    pub fn wheel(&mut self, at_dp: (f32, f32), delta_dp: (f32, f32)) {
        self.scroll_input(ScrollInputPhase::Step, at_dp, delta_dp);
        self.frame();
    }

    /// A two-finger trackpad scroll at `at_dp`: a [`ScrollInputPhase::Begin`] with the first delta
    /// (the delta that picks the axis), then one [`ScrollInputPhase::Update`] per entry of
    /// `deltas_dp` (dp, x then y), a frame drawn after each and one frame apart, then a
    /// [`ScrollInputPhase::End`] with `release_dp`, the release velocity in dp/s (x then y). It
    /// draws no frame after the end: a fling the end starts runs in the frames the test draws.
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

    /// One scroll input at the clock, at a point and with a delta in dp.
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

    /// The middle of the one node the finder matches, in dp.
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

    /// Moves the clock past the double-tap time after the last tap's lift.
    fn wait_out_double_tap(&mut self) {
        if let Some(up_ns) = self.last_tap_up_ns {
            // The arena's check is inclusive: one ns more is a different tap.
            self.now_ns = self.now_ns.max(up_ns + DOUBLE_TAP_NS + 1);
        }
    }

    fn press_and_lift(&mut self, x_dp: f32, y_dp: f32) {
        self.pointer(PointerPhase::Down, x_dp, y_dp);
        self.advance_ms(TAP_HOLD_MS);
        self.pointer(PointerPhase::Up, x_dp, y_dp);
        self.last_tap_up_ns = Some(self.now_ns);
    }

    /// One finger event at the clock, at a point in dp.
    fn pointer(&mut self, phase: PointerPhase, x_dp: f32, y_dp: f32) {
        let event = self.pointer_event(phase, x_dp, y_dp);
        self.app.pointer(event);
    }

    /// One press or release of a mouse's secondary button at the clock, at a point in dp.
    fn secondary_button(&mut self, phase: PointerPhase, x_dp: f32, y_dp: f32) {
        let event = self
            .pointer_event(phase, x_dp, y_dp)
            .with_kind(PointerKind::Mouse)
            .with_button(PointerButton::Secondary);
        self.app.pointer(event);
    }

    /// An event of pointer 0 at the clock, at a point in dp.
    fn pointer_event(&self, phase: PointerPhase, x_dp: f32, y_dp: f32) -> PointerEvent {
        let (x, y) = (x_dp * self.scale, y_dp * self.scale);
        PointerEvent::touch(phase, 0, x, y, self.now_ns)
    }
}
