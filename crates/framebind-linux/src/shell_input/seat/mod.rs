//! Turns pointer and touch steps into calls on the app.
//!
//! An open press, scroll or hover ends on every way out: the compositor's own end, a lost device, a
//! suspended window and the close. After a panic the app's state is not trusted, so the window
//! closes without another call into it.

use framebind_host::host::{AccentHold, HostCore, PointerSample};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::LinuxInput;
use crate::wayland::cursor::{CursorChange, shape_of};
use crate::wayland::input::{InputStep, Moment};
use crate::wayland::pointer::{PointerSignal, PointerState};
use crate::wayland::seat::Devices;
use crate::wayland::touch::{TouchSignal, TouchState};
use framebind_host::driver::Driver;

#[derive(Default)]
pub(super) struct SeatInput {
    pointer: PointerState,
    touches: TouchState,
    /// The devices the seat has.
    devices: Devices,
}

impl SeatInput {
    /// Ends open presses and scrolls, without a tap or a fling. `wanted` as in [`carry_out`].
    pub(super) fn end(
        &mut self,
        core: &mut HostCore,
        accent: &mut impl AccentHold,
        wanted: &mut Option<bool>,
    ) {
        let mut emit = carry_out(core, accent, wanted);
        self.pointer.end(&mut emit);
        self.touches.end(&mut emit);
    }
}

/// The driver's entry points for the seat's events.
pub(crate) trait SeatEvents {
    /// Handles one pointer event. `None` if nothing reached the app: the event waits for its frame,
    /// its hover waits for [`SeatEvents::settle_hover`], or it was dropped.
    fn pointer(&mut self, signal: PointerSignal, now_ns: i64) -> Option<NextWake>;

    /// Tells the app where the pointer hovers, once for all moves that were read together.
    fn settle_hover(&mut self, now_ns: i64) -> Option<NextWake>;

    /// Handles one touch event, as [`SeatEvents::pointer`]. A waiting hover is delivered first,
    /// because a touch ends it.
    fn touch(&mut self, signal: TouchSignal, now_ns: i64) -> Option<NextWake>;

    /// Sets the devices the seat has now, and ends what a lost device left open.
    fn devices(&mut self, offered: Devices, now_ns: i64) -> NextWake;

    /// The change needed to show the app's cursor, if any. Call it after every call into the app
    /// and after every frame, because the content under a resting pointer can move.
    fn cursor_change(&mut self) -> Option<CursorChange>;

    /// Shows `shape` instead of the app's cursor, or the app's again with `None`. Used over the
    /// resize edges of the window's own frame.
    fn hold_cursor(&mut self, shape: Option<u32>) -> Option<CursorChange>;
}

impl<W: SurfaceWindow> SeatEvents for Driver<W, LinuxInput> {
    fn pointer(&mut self, signal: PointerSignal, now_ns: i64) -> Option<NextWake> {
        let moment = moment(self, self.shell_input.seat.touches.is_pressed(), now_ns)?;
        let mut wanted = None;
        self.shell_input.seat.pointer.event(
            signal,
            &moment,
            &mut carry_out(&mut self.core, &mut self.shell_input.keyboard, &mut wanted),
        );
        wanted.map(|wanted| self.input(wanted, now_ns))
    }

    fn settle_hover(&mut self, now_ns: i64) -> Option<NextWake> {
        if self.is_closed() {
            return None;
        }
        let mut wanted = None;
        let mut emit = carry_out(&mut self.core, &mut self.shell_input.keyboard, &mut wanted);
        self.shell_input.seat.pointer.settle(&mut emit);
        drop(emit);
        wanted.map(|wanted| self.input(wanted, now_ns))
    }

    fn touch(&mut self, signal: TouchSignal, now_ns: i64) -> Option<NextWake> {
        let moment = moment(self, self.shell_input.seat.pointer.is_pressed(), now_ns)?;
        let mut wanted = None;
        let mut emit = carry_out(&mut self.core, &mut self.shell_input.keyboard, &mut wanted);
        self.shell_input.seat.pointer.settle(&mut emit);
        self.shell_input
            .seat
            .touches
            .event(signal, &moment, &mut emit);
        drop(emit);
        wanted.map(|wanted| self.input(wanted, now_ns))
    }

    fn devices(&mut self, offered: Devices, now_ns: i64) -> NextWake {
        if self.is_closed() {
            return NextWake::Unchanged;
        }
        let held = std::mem::replace(&mut self.shell_input.seat.devices, offered);
        let mut wanted = None;
        if held.pointer && !offered.pointer {
            let mut emit = carry_out(&mut self.core, &mut self.shell_input.keyboard, &mut wanted);
            self.shell_input.seat.pointer.leave(&mut emit);
        }
        if held.touch && !offered.touch {
            let mut emit = carry_out(&mut self.core, &mut self.shell_input.keyboard, &mut wanted);
            self.shell_input.seat.touches.end(&mut emit);
        }
        if held.keyboard && !offered.keyboard {
            self.shell_input.keyboard.leave(&mut self.core, &mut wanted);
        }
        self.input(wanted.unwrap_or(false), now_ns)
    }

    fn cursor_change(&mut self) -> Option<CursorChange> {
        let shape = shape_of(self.core.cursor());
        self.shell_input.seat.pointer.cursor.change_to(shape)
    }

    fn hold_cursor(&mut self, shape: Option<u32>) -> Option<CursorChange> {
        self.shell_input.seat.pointer.cursor.hold(shape);
        self.cursor_change()
    }
}

/// `None` if the window takes no input, because it has no size yet or is closed.
fn moment<W: SurfaceWindow>(
    driver: &Driver<W, LinuxInput>,
    others_pressed: bool,
    now_ns: i64,
) -> Option<Moment> {
    let viewport = driver.viewport().filter(|_| !driver.is_closed())?;
    Some(Moment {
        viewport,
        now_ns,
        others_pressed,
    })
}

/// Applies each step to `core`. `wanted` becomes `Some` with the first step, and true once one
/// needs a frame.
fn carry_out<'a, A: AccentHold>(
    core: &'a mut HostCore,
    accent: &'a mut A,
    wanted: &'a mut Option<bool>,
) -> impl FnMut(InputStep) + use<'a, A> {
    move |step| {
        let wants = match step {
            InputStep::Touch {
                action,
                button,
                pointer,
                tool_type,
                x_px,
                y_px,
                time_ns,
            } => core.mouse_button(
                PointerSample::new(action, pointer, tool_type, x_px, y_px, time_ns),
                button,
                accent,
            ),
            InputStep::Cancel { pointer, time_ns } => core.cancel_pointer(pointer, time_ns),
            InputStep::Hover {
                x_px,
                y_px,
                time_ns,
            } => core.hover(x_px, y_px, time_ns),
            InputStep::HoverEnd => core.hover_end(),
            InputStep::Scroll(input) => core.scroll_input(input),
        };
        *wanted = Some(wanted.unwrap_or(false) | wants);
    }
}

#[cfg(test)]
mod tests;
