//! The shell's seat input: the pointer and the touches of the seat over the window, what is open of
//! them, and the calls their steps make on the app's core.
//!
//! Whatever opens a press, a scroll or a hover ends it too, on every way out: the compositor's
//! own end (`wayland::pointer`, `wayland::touch`), a device or the whole seat gone
//! ([`SeatEvents::devices`]), the window suspended ([`Driver::configure`]) and its close
//! ([`Driver::finish`]). A panic is the exception: the app's state is not trusted after it, so
//! the window closes with no further call into the app.

use framebind_host::host::{AccentHold, AccessibilitySync, HostCore, PointerSample};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::LinuxInput;
use crate::wayland::cursor::{CursorChange, shape_of};
use crate::wayland::input::{InputStep, Moment};
use crate::wayland::pointer::{PointerSignal, PointerState};
use crate::wayland::seat::Devices;
use crate::wayland::touch::{TouchSignal, TouchState};
use framebind_host::driver::Driver;

/// What the shell keeps of the seat's pointer and touches.
#[derive(Default)]
pub(super) struct SeatInput {
    pointer: PointerState,
    touches: TouchState,
    /// The devices the shell holds.
    devices: Devices,
}

impl SeatInput {
    /// Ends the presses and the scroll that are open, with no tap and no fling, with the
    /// keyboard's held `accent`; `wanted` as [`carry_out`]'s.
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

/// The seat's events, as the shell hands them to the driver.
pub(crate) trait SeatEvents {
    /// Takes one event of the pointer, received at `now_ns`. `None` when nothing reached the
    /// app: the event waits for its frame, its hover waits for [`SeatEvents::settle_hover`], or
    /// it is dropped. No heap operation of its own.
    fn pointer(&mut self, signal: PointerSignal, now_ns: i64) -> Option<NextWake>;

    /// Everything the connection had is handled: the app is told where the pointer hovers, once
    /// for all its moves. `None` when no hover waits.
    fn settle_hover(&mut self, now_ns: i64) -> Option<NextWake>;

    /// Takes one event of the touch screen, as [`SeatEvents::pointer`] does one of the pointer. A
    /// hover that waits comes first: a touch ends the hover.
    fn touch(&mut self, signal: TouchSignal, now_ns: i64) -> Option<NextWake>;

    /// The devices the seat has now; none when the seat is gone. What a lost device left open
    /// ends. The shell holds exactly `offered` after this.
    fn devices(&mut self, offered: Devices, now_ns: i64) -> NextWake;

    /// What to set so that the cursor the app asks for shows; `None` when it shows already or
    /// the pointer is not over the window. The shell asks after every call that reached the app
    /// and after every frame, since a layout change moves what is under a pointer that did not.
    fn cursor_change(&mut self) -> Option<CursorChange>;

    /// Holds `shape` over the app's cursor while the pointer is over a resize edge of the
    /// window's own frame, or lets go with `None`; then what to set, as
    /// [`SeatEvents::cursor_change`] answers.
    fn hold_cursor(&mut self, shape: Option<u32>) -> Option<CursorChange>;
}

impl<W: SurfaceWindow, A: AccessibilitySync> SeatEvents for Driver<W, LinuxInput, A> {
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

/// What the decoders know of `driver`'s window at `now_ns`, or `None` when it takes no input: it
/// has no size yet, or is closed.
fn moment<W: SurfaceWindow, A: AccessibilitySync>(
    driver: &Driver<W, LinuxInput, A>,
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

/// Makes each step's call on `core`, with the keyboard's held `accent`. `wanted` is `Some` once a
/// step came, and true when one of them wants a frame.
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
