//! The driver's input: the pointer and the touches of the seat over the window, what is open of
//! them, and the calls their steps make on the app's core.
//!
//! Whatever opens a press, a scroll or a hover ends it too, on every way out: the compositor's
//! own end (`wayland::pointer`, `wayland::touch`), a device or the whole seat gone
//! ([`Driver::devices`]), the window suspended ([`Driver::configure`]) and its close
//! ([`Driver::finish`]). A panic is the exception: the app's state is not trusted after it, so
//! the window closes with no further call into the app.

use framebind_host::host::{HostCore, PointerSample};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::Driver;
use crate::wayland::cursor::{CursorChange, shape_of};
use crate::wayland::input::{InputStep, Moment};
use crate::wayland::pointer::{PointerSignal, PointerState};
use crate::wayland::seat::Devices;
use crate::wayland::touch::{TouchSignal, TouchState};

/// No time: the core keeps the last one (`touch_time`).
pub(super) const NO_TIME: i64 = 0;

/// What the driver keeps of the seat.
#[derive(Default)]
pub(super) struct SeatInput {
    pointer: PointerState,
    touches: TouchState,
    /// The devices the shell holds.
    devices: Devices,
}

impl<W: SurfaceWindow> Driver<W> {
    /// Takes one event of the pointer, received at `now_ns`. `None` when nothing reached the
    /// app: the event waits for its frame, or is dropped. No heap operation of its own.
    pub(crate) fn pointer(&mut self, signal: PointerSignal, now_ns: i64) -> Option<NextWake> {
        let moment = self.moment(self.seat.touches.is_pressed(), now_ns)?;
        let mut wanted = None;
        self.seat
            .pointer
            .event(signal, &moment, &mut carry_out(&mut self.core, &mut wanted));
        wanted.map(|wanted| self.input(wanted, now_ns))
    }

    /// Takes one event of the touch screen, as [`Driver::pointer`] does one of the pointer.
    pub(crate) fn touch(&mut self, signal: TouchSignal, now_ns: i64) -> Option<NextWake> {
        let moment = self.moment(self.seat.pointer.is_pressed(), now_ns)?;
        let mut wanted = None;
        self.seat
            .touches
            .event(signal, &moment, &mut carry_out(&mut self.core, &mut wanted));
        wanted.map(|wanted| self.input(wanted, now_ns))
    }

    /// The devices the seat has now; none when the seat is gone. What a lost device left open
    /// ends. The shell holds exactly `offered` after this.
    pub(crate) fn devices(&mut self, offered: Devices, now_ns: i64) -> NextWake {
        if self.closed {
            return NextWake::Unchanged;
        }
        let held = std::mem::replace(&mut self.seat.devices, offered);
        let mut wanted = None;
        if held.pointer && !offered.pointer {
            let mut emit = carry_out(&mut self.core, &mut wanted);
            self.seat.pointer.leave(now_ns, &mut emit);
        }
        if held.touch && !offered.touch {
            let mut emit = carry_out(&mut self.core, &mut wanted);
            self.seat.touches.end(now_ns, &mut emit);
        }
        self.input(wanted.unwrap_or(false), now_ns)
    }

    /// Ends everything that is open, with no tap and no fling. The caller decides what wakes the
    /// app next.
    pub(super) fn end_input(&mut self, now_ns: i64) {
        let mut wanted = None;
        let mut emit = carry_out(&mut self.core, &mut wanted);
        self.seat.pointer.end(now_ns, &mut emit);
        self.seat.touches.end(now_ns, &mut emit);
    }

    /// What to set so that the cursor the app asks for shows; `None` when it shows already or
    /// the pointer is not over the window. The shell asks after every call that reached the app
    /// and after every frame, since a layout change moves what is under a pointer that did not.
    pub(crate) fn cursor_change(&mut self) -> Option<CursorChange> {
        let shape = shape_of(self.core.cursor());
        self.seat.pointer.cursor.change_to(shape)
    }

    /// What the decoders know of the window at `now_ns`, or `None` when it takes no input: it has
    /// no size yet, or is closed.
    fn moment(&self, others_pressed: bool, now_ns: i64) -> Option<Moment> {
        let viewport = self.size.last().filter(|_| !self.closed)?;
        Some(Moment {
            viewport,
            now_ns,
            others_pressed,
        })
    }
}

/// Makes each step's call on `core`. `wanted` is `Some` once a step came, and true when one of
/// them wants a frame.
fn carry_out<'a>(
    core: &'a mut HostCore,
    wanted: &'a mut Option<bool>,
) -> impl FnMut(InputStep) + use<'a> {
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
