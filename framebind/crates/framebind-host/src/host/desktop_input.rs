//! What a desktop host sends beside touches and hover: the buttons of a mouse, a wheel's and a
//! trackpad's scrolling, and the fling curve of a host that runs no platform fling.

use framebind_core::{
    FlingConfig, FlingCurve, PointerButton, PointerEvent, PointerPhase, ScrollInput,
    ScrollInputPhase,
};

use super::touch_input::Verdict;
use super::{ACTION_DOWN, ACTION_POINTER_DOWN, ACTION_POINTER_UP, ACTION_UP, MAX_POINTER_ID};
use super::{AccentHold, HostCore, PointerSample, pointer_kind, touch_time};

impl HostCore {
    /// One button of a mouse going down or up, or a move with a button down
    /// (`PointerEvent::with_button`). Returns true when a frame is wanted. `sample` is the
    /// mouse's, with one pointer id for all its buttons, and is checked as [`HostCore::touch`]
    /// checks a touch.
    ///
    /// The primary button is a touch. Any other one presses and releases only, so a move of it
    /// does nothing, and its press ends no gesture that is open: the app keeps the two apart.
    ///
    /// `accent` is the platform's held dead key, if it has one. A primary press drops it, as a
    /// touch does, and so does the release of the back button while the app can go back, as
    /// [`HostCore::back`] does. The other buttons move neither the caret nor the focus, so they
    /// leave it.
    ///
    /// A click another app's window covers is dropped as a touch is, each button by itself. One
    /// covered between its press and its release ends every press that is open.
    pub fn mouse_button(
        &mut self,
        sample: PointerSample,
        button: PointerButton,
        accent: &mut impl AccentHold,
    ) -> bool {
        if button == PointerButton::Primary {
            return self.touch(sample, accent);
        }
        let Some(id) = u32::try_from(sample.pointer)
            .ok()
            .filter(|&id| id <= MAX_POINTER_ID)
        else {
            return false;
        };
        let phase = match sample.action {
            // An `Up` always goes through so the press ends; the app clicks only on a finite one.
            ACTION_UP | ACTION_POINTER_UP => PointerPhase::Up,
            ACTION_DOWN | ACTION_POINTER_DOWN if sample.x.is_finite() && sample.y.is_finite() => {
                PointerPhase::Down
            }
            _ => return false,
        };
        let time_ns = touch_time(self.last_touch_ns, sample.time_ns);
        self.last_touch_ns = time_ns;
        // A filter of its own: in the pointers' one a covered right click would take the moves
        // and the release of a primary press of the same mouse with it.
        let event =
            match self
                .obscured_buttons
                .judge(sample.action, button_place(button), sample.flags)
            {
                Verdict::Pass => PointerEvent::touch(phase, id, sample.x, sample.y, time_ns)
                    .with_kind(pointer_kind(sample.tool_type))
                    .with_button(button),
                Verdict::Drop => return false,
                Verdict::Cancel => PointerEvent::cancel(time_ns),
            };
        let goes_back = button == PointerButton::Back
            && event.phase == PointerPhase::Up
            && self.app.can_go_back();
        let mut wanted = goes_back && accent.drop_accent(&mut self.app);
        wanted |= self.pointer(event);
        self.frame_due |= wanted;
        wanted
    }

    /// One wheel step or one phase of a trackpad scroll (`App::scroll_input`), in physical px
    /// from the surface's top left, at the platform's time. Returns true when a frame is wanted.
    /// An input with a position, a delta or a velocity that is not finite is refused (false) with
    /// nothing changed, the last pointer time included.
    ///
    /// The time goes the way a touch's does ([`touch_time`]), and touches, hover and scrolling
    /// share the last one, so the app never sees a time that goes back.
    pub fn scroll_input(&mut self, mut input: ScrollInput) -> bool {
        if !is_finite(&input) {
            return false;
        }
        input.time_ns = touch_time(self.last_touch_ns, input.time_ns);
        self.last_touch_ns = input.time_ns;
        let wanted = self.app.scroll_input(input);
        self.frame_due |= wanted;
        wanted
    }

    /// Sets the fling of an app that `chosen` a curve (`AppConfig::fling_curve`) on a host that
    /// runs no platform fling: [`FlingCurve::Decay`] for the default [`FlingCurve::Host`], which
    /// such a host cannot serve, and the app's own choice otherwise, with the framework's speed
    /// limits. Called once at start, before the first frame, so the first release uses it.
    pub fn run_own_flings(&mut self, chosen: FlingCurve) {
        let curve = match chosen {
            FlingCurve::Host => FlingCurve::Decay,
            own => own,
        };
        let limits = FlingConfig::default();
        self.app
            .set_fling_config(FlingConfig::new(curve, limits.min_speed, limits.max_speed));
    }
}

/// The place of `button` in the filter of covered clicks, which has 32.
fn button_place(button: PointerButton) -> u32 {
    match button {
        PointerButton::Primary => 0,
        PointerButton::Secondary => 1,
        PointerButton::Middle => 2,
        PointerButton::Back => 3,
        PointerButton::Forward => 4,
        _ => 5,
    }
}

/// Whether every number of `input` is finite.
fn is_finite(input: &ScrollInput) -> bool {
    let velocity = match input.phase {
        ScrollInputPhase::End { velocity } => velocity,
        _ => [0.0; 2],
    };
    [input.x_px, input.y_px, input.dx_px, input.dy_px]
        .into_iter()
        .chain(velocity)
        .all(f32::is_finite)
}
