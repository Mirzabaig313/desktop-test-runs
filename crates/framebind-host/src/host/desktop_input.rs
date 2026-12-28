//! Input that only desktops have: mouse buttons, wheel and trackpad scrolling, and flings of the
//! framework's own.

use framebind_core::{
    FlingConfig, FlingCurve, PointerButton, PointerEvent, PointerPhase, ScrollInput,
    ScrollInputPhase,
};

use super::touch_input::Verdict;
use super::{ACTION_DOWN, ACTION_POINTER_DOWN, ACTION_POINTER_UP, ACTION_UP};
use super::{AccentHold, HostCore, PointerSample, pointer_id, pointer_kind};

impl HostCore {
    /// Handles a mouse button going down or up, or a move with one down. Returns true if a frame is
    /// wanted. `sample` uses one pointer id for all buttons and is checked as in
    /// [`HostCore::touch`].
    ///
    /// The primary button is a touch. The others only press and release, and never end an open
    /// gesture. A primary press and a back that the app will handle drop a held accent.
    ///
    /// A click that another app's window covers is dropped, separately for each button. If the
    /// window gets covered between press and release, every open press ends.
    pub fn mouse_button(
        &mut self,
        sample: PointerSample,
        button: PointerButton,
        accent: &mut impl AccentHold,
    ) -> bool {
        if button == PointerButton::Primary {
            return self.touch(sample, accent);
        }
        let Some(id) = pointer_id(sample.pointer) else {
            return false;
        };
        let phase = match sample.action {
            // An `Up` always ends the press. The app only clicks if the position is finite.
            ACTION_UP | ACTION_POINTER_UP => PointerPhase::Up,
            ACTION_DOWN | ACTION_POINTER_DOWN if sample.x.is_finite() && sample.y.is_finite() => {
                PointerPhase::Down
            }
            _ => return false,
        };
        let time_ns = self.take_event_time(sample.time_ns);
        // Its own filter: in the shared one, a covered right click would also drop the moves and
        // the release of a primary press.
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

    /// Handles a wheel step or a phase of a trackpad scroll (`App::scroll_input`), in physical px.
    /// Returns true if a frame is wanted. Values that are not finite are refused. The time is
    /// checked as a touch's ([`touch_time`](super::touch_time)).
    pub fn scroll_input(&mut self, mut input: ScrollInput) -> bool {
        if !is_finite(&input) {
            return false;
        }
        input.time_ns = self.take_event_time(input.time_ns);
        let wanted = self.app.scroll_input(input);
        self.frame_due |= wanted;
        wanted
    }

    /// Sets the fling curve on a host that has no platform flings: `chosen`, or
    /// [`FlingCurve::Decay`] in place of [`FlingCurve::Host`]. Call it once, before the first
    /// frame.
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

/// The filter's bit for `button`.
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
