//! The driver's input: the pointer and the touches of the seat over the window, what is open of
//! them, and the calls their steps make on the app's core.
//!
//! Whatever opens a press, a scroll or a hover ends it too, on every way out: the compositor's
//! own end (`wayland::pointer`, `wayland::touch`), a device or the whole seat gone
//! ([`Driver::devices`]), the window suspended ([`Driver::configure`]) and its close
//! ([`Driver::finish`]). A panic is the exception: the app's state is not trusted after it, so
//! the window closes with no further call into the app.

use framebind_host::host::{AccentHold, HostCore, PointerSample};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::Driver;
use crate::wayland::cursor::{CursorChange, shape_of};
use crate::wayland::input::{InputStep, Moment};
use crate::wayland::pointer::{PointerSignal, PointerState};
use crate::wayland::seat::Devices;
use crate::wayland::touch::{TouchSignal, TouchState};

/// What the driver keeps of the seat's pointer and touches.
#[derive(Default)]
pub(super) struct SeatInput {
    pointer: PointerState,
    touches: TouchState,
    /// The devices the shell holds.
    devices: Devices,
}

impl<W: SurfaceWindow> Driver<W> {
    /// Takes one event of the pointer, received at `now_ns`. `None` when nothing reached the
    /// app: the event waits for its frame, its hover waits for [`Driver::settle_hover`], or it is
    /// dropped. No heap operation of its own.
    pub(crate) fn pointer(&mut self, signal: PointerSignal, now_ns: i64) -> Option<NextWake> {
        let moment = self.moment(self.seat.touches.is_pressed(), now_ns)?;
        let mut wanted = None;
        self.seat.pointer.event(
            signal,
            &moment,
            &mut carry_out(&mut self.core, &mut self.keyboard, &mut wanted),
        );
        wanted.map(|wanted| self.input(wanted, now_ns))
    }

    /// Everything the connection had is handled: the app is told where the pointer hovers, once
    /// for all its moves. `None` when no hover waits.
    pub(crate) fn settle_hover(&mut self, now_ns: i64) -> Option<NextWake> {
        if self.closed {
            return None;
        }
        let mut wanted = None;
        let mut emit = carry_out(&mut self.core, &mut self.keyboard, &mut wanted);
        self.seat.pointer.settle(&mut emit);
        drop(emit);
        wanted.map(|wanted| self.input(wanted, now_ns))
    }

    /// Takes one event of the touch screen, as [`Driver::pointer`] does one of the pointer. A
    /// hover that waits comes first: a touch ends the hover.
    pub(crate) fn touch(&mut self, signal: TouchSignal, now_ns: i64) -> Option<NextWake> {
        let moment = self.moment(self.seat.pointer.is_pressed(), now_ns)?;
        let mut wanted = None;
        let mut emit = carry_out(&mut self.core, &mut self.keyboard, &mut wanted);
        self.seat.pointer.settle(&mut emit);
        self.seat.touches.event(signal, &moment, &mut emit);
        drop(emit);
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
            let mut emit = carry_out(&mut self.core, &mut self.keyboard, &mut wanted);
            self.seat.pointer.leave(&mut emit);
        }
        if held.touch && !offered.touch {
            let mut emit = carry_out(&mut self.core, &mut self.keyboard, &mut wanted);
            self.seat.touches.end(&mut emit);
        }
        if held.keyboard && !offered.keyboard {
            self.keyboard.leave(&mut self.core, &mut wanted);
        }
        self.input(wanted.unwrap_or(false), now_ns)
    }

    /// Ends everything that is open, with no tap and no fling: a held key, a dead key, the
    /// presses and the scroll. Returns whether a frame is wanted; the caller decides what wakes
    /// the app next.
    pub(super) fn end_input(&mut self) -> bool {
        let mut wanted = None;
        self.keyboard.end(&mut self.core, &mut wanted);
        let mut emit = carry_out(&mut self.core, &mut self.keyboard, &mut wanted);
        self.seat.pointer.end(&mut emit);
        self.seat.touches.end(&mut emit);
        drop(emit);
        self.after_app_call() | wanted.unwrap_or(false)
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
