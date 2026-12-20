//! The driver between a desktop window and the app: it takes what the shell decoded from the
//! OS (a configure's size, a frame callback, the deadline timer, a wake) as plain numbers, runs
//! the app, and answers what the shell does next with its frame source and its timer
//! ([`NextWake`]). It holds no OS object of its own: the shell's window is the `W` of its surface
//! slot, so the driver's tests run on any machine with the fake backend.
//!
//! What it owns:
//! - the app, in [`HostCore`], with the control density set to [`Density::Compact`] (desktop
//!   spec §13.3);
//! - the arming of the frame source ([`VsyncArm`]): a frame callback draws only when a frame
//!   was wanted (`docs/host-contract.md` §3);
//! - the size step ([`WindowSize`]) and the surface slot, whose first configure makes the
//!   backend and draws the first frame at once: a Wayland compositor need not send a frame
//!   callback to a surface with no buffer yet. It is the one frame no tick draws. A later
//!   configure only sets the size and asks for a tick, because Mesa's FIFO present waits, with
//!   no limit, for the compositor to show the frame before it: a hidden window that presented
//!   twice would hold the render thread, and the close waits for that thread;
//! - whether the window is suspended (`xdg_toplevel`'s state): then nothing is drawn and no tick
//!   is asked for until it is shown again;
//! - the shell's input over the window ([`ShellInput`]): what is open of it ends with the
//!   window's suspension and its close;
//! - the close path ([`Driver::close`]): the plugin queue closed, the render thread stopped,
//!   then the window dropped, in that order, once; and the process's exit code
//!   ([`Driver::finish`]).
//!
//! Every handler the shell runs for the OS goes through [`guard_dispatch`], so a panic in it is
//! logged as `panic=dispatch`, closes the window once, and never unwinds into the OS's C code
//! (desktop spec §14.9).

use framebind_core::image::Zeroizing;
use framebind_core::{Density, FieldKeyRules, FlingCurve, PlatformRequest};
use framebind_host::boundary::guard_callback;
use framebind_host::host::viewport::Viewport;
use framebind_host::host::{HostCore, Log, NoAccessibility};
use framebind_host::surface::{SurfaceSlot, SurfaceWindow};
use framebind_host::vsync_arm::{NextWake, VsyncArm};
use framebind_render::backend::RenderBackend;
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;

pub(crate) use window_size::Configure;
use window_size::{Configured, WindowSize};

#[cfg(test)]
pub(crate) mod testing;
mod window_size;

/// The exit code after a panic in a handler of the event loop closed the window: Rust's own
/// code for a process whose main thread panicked.
pub(crate) const DISPATCH_PANIC_EXIT_CODE: i32 = 101;

/// The entry name a panic in a handler of the event loop logs: `panic=dispatch`.
const DISPATCH_ENTRY: &str = "dispatch";

/// A desktop window's scale until the host reads the output's: the host sets no buffer scale,
/// so a surface pixel is a physical pixel.
pub(crate) const UNSCALED: f32 = 1.0;

/// What a desktop shell keeps of one window's input beside the driver: the presses, the held key
/// and the dead key that are open, and how it takes the app's platform requests.
pub(crate) trait ShellInput: Default {
    /// Ends everything that is open, with no tap and no fling, then does what
    /// [`ShellInput::after_app_call`] does. True when a frame is wanted.
    fn end(&mut self, core: &mut HostCore) -> bool;
    /// What follows every call into the app, a frame included. True when a frame is wanted. No
    /// heap operation of its own.
    fn after_app_call(&mut self, core: &mut HostCore) -> bool;
    /// Whether a held key repeats on a timer of the shell's, so the app is not at rest.
    fn is_repeating(&self) -> bool;
}

/// The app in its window (module docs). `W` is the shell's window, which the surface slot drops
/// after the render thread has stopped; `I` is the shell's input over it.
pub(crate) struct Driver<W: SurfaceWindow, I: ShellInput> {
    pub(crate) core: HostCore,
    /// The shell's input over the window.
    pub(crate) shell_input: I,
    surface: SurfaceSlot<W>,
    arm: VsyncArm,
    size: WindowSize,
    suspended: bool,
    /// The ticks that handed no frame to the renderer.
    empty_ticks: u64,
    accessibility: NoAccessibility,
    errors: Log,
    closed: bool,
    /// The process's exit code once the event loop is to end.
    exit: Option<i32>,
}

impl<W: SurfaceWindow, I: ShellInput> Driver<W, I> {
    /// The driver of `core`'s app, with no window yet; `errors` takes the guard's lines. It sets
    /// the desktop's control density, the fling of an app that chose `fling`
    /// ([`HostCore::run_own_flings`]: Linux has no scroller of its own) and what keys do in a
    /// field on Linux ([`FieldKeyRules`]) before the first frame.
    pub(crate) fn new(mut core: HostCore, fling: FlingCurve, errors: Log) -> Driver<W, I> {
        core.control_density(Density::Compact);
        core.run_own_flings(fling);
        core.field_key_rules(
            FieldKeyRules::new()
                .with_clipboard_keys(true)
                .with_alt_shortcuts(true),
        );
        Driver {
            core,
            shell_input: I::default(),
            surface: SurfaceSlot::default(),
            arm: VsyncArm::new(),
            size: WindowSize::default(),
            suspended: false,
            empty_ticks: 0,
            accessibility: NoAccessibility,
            errors,
            closed: false,
            exit: None,
        }
    }

    /// The surface's size in physical pixels, `None` while no backend draws.
    #[cfg(test)]
    pub(crate) fn size(&self) -> Option<Size> {
        let viewport = self.size.last().filter(|_| self.surface.is_attached())?;
        Some(Size {
            w: viewport.width_px,
            h: viewport.height_px,
        })
    }

    /// What a configure asks for, applied at `now_ns` on the frame clock. The first one takes
    /// the shell's `window`, attaches a backend `make` creates for it and draws a frame at once,
    /// whatever its state: a window with no frame is shown nowhere. A later one with a new size
    /// resizes, and the next tick draws the size (module docs), also when the size came while
    /// the window was suspended. A window that becomes suspended ends the input that is open and
    /// cancels the timer. A refused size, or the same size and state again, changes nothing and
    /// allocates nothing. A failed `make` returns its error with nothing attached and the window
    /// dropped.
    pub(crate) fn configure<E>(
        &mut self,
        asked: Configure,
        now_ns: i64,
        window: &mut Option<W>,
        make: impl FnOnce(&W, Size, &RendererConfig) -> Result<Box<dyn RenderBackend>, E>,
    ) -> Result<NextWake, E> {
        if self.closed {
            return Ok(NextWake::Unchanged);
        }
        let was_suspended = std::mem::replace(&mut self.suspended, asked.suspended);
        if self.suspended && !was_suspended {
            self.end_input();
        }
        let mut resized = false;
        if let Configured::Resized(viewport) =
            self.size.configure(asked.width, asked.height, UNSCALED)
        {
            let size = Size {
                w: viewport.width_px,
                h: viewport.height_px,
            };
            if !self.surface.is_attached() {
                let Some(window) = window.take() else {
                    return Ok(NextWake::Unchanged);
                };
                self.surface.create(&mut self.core, window, size, make)?;
                return Ok(self.draw(now_ns));
            }
            self.core.resize(size);
            resized = true;
        }
        Ok(match (was_suspended, self.suspended) {
            (false, true) => NextWake::Nothing,
            (true, true) => NextWake::Unchanged,
            (true, false) => self.input(true, now_ns),
            (false, false) if resized => self.input(true, now_ns),
            (false, false) => NextWake::Unchanged,
        })
    }

    /// A tick of the frame source at `now_ns`: one frame when the source was armed, nothing
    /// otherwise. A tick that comes while the window is suspended draws nothing: the return
    /// asks for another.
    pub(crate) fn tick(&mut self, now_ns: i64) -> NextWake {
        if self.closed {
            return NextWake::Unchanged;
        }
        let before = self.core.submitted_frames();
        let next = if self.arm.take_tick() && !self.suspended {
            self.draw(now_ns)
        } else {
            NextWake::Unchanged
        };
        if self.core.submitted_frames() == before {
            self.empty_ticks += 1;
        }
        next
    }

    /// How many ticks handed no frame to the renderer: wakes of the process that showed nothing.
    pub(crate) fn empty_ticks(&self) -> u64 {
        self.empty_ticks
    }

    /// The deadline timer fired: one tick asked for, or nothing new.
    pub(crate) fn deadline_reached(&mut self) -> NextWake {
        if self.closed || self.suspended {
            return NextWake::Unchanged;
        }
        self.arm.deadline_reached()
    }

    /// A wake at `now_ns`: the plugin replies, events and `ui_channel` values waiting for the UI
    /// thread are delivered, and a frame is asked for when one ran.
    pub(crate) fn wake(&mut self, now_ns: i64) -> NextWake {
        if self.closed {
            return NextWake::Unchanged;
        }
        let ran = self.core.deliver_plugin();
        self.input(ran, now_ns)
    }

    /// What wakes the app next after a call into it that is not a frame, from whether it wanted
    /// a frame. Before the window has a surface nothing is asked: the first configure draws.
    /// Nor while it is suspended: the return asks for a tick.
    pub(crate) fn input(&mut self, wanted: bool, now_ns: i64) -> NextWake {
        let wanted = self.shell_input.after_app_call(&mut self.core) | wanted;
        if self.closed || self.suspended || !self.surface.is_attached() {
            return NextWake::Unchanged;
        }
        let deadline_ns = self.core.next_deadline_ns(&self.accessibility);
        self.arm.after_input(wanted, deadline_ns, now_ns)
    }

    /// One frame at `now_ns`, and what wakes the app after it.
    fn draw(&mut self, now_ns: i64) -> NextWake {
        let drawn = self.core.frame(now_ns, &mut self.accessibility);
        let wanted = self.shell_input.after_app_call(&mut self.core) | drawn;
        let deadline_ns = self.core.next_deadline_ns(&self.accessibility);
        self.arm.after_frame(wanted, deadline_ns, now_ns)
    }

    /// The close path, once: the plugin queue is closed (calls in flight end with
    /// `HostGone`), the render thread stops and drops the backend, and only then the window
    /// goes. The shell drops its own objects and the connection after this returns.
    pub(crate) fn close(&mut self) {
        if !std::mem::replace(&mut self.closed, true) {
            self.core.plugin_native().close();
        }
        // Again on a second call: a no-op after a release that finished, and the release itself
        // after a first close that a panic cut short.
        self.surface.release(&mut self.core);
    }

    /// Ends the event loop with `code`, the input that is open and the window, in that order.
    /// The first code given wins, and it is set before app code runs, so a panic there does not
    /// lose it.
    pub(crate) fn finish(&mut self, code: i32) {
        self.exit.get_or_insert(code);
        if !self.closed {
            self.end_input();
        }
        self.close();
    }

    /// The process's exit code once the event loop is to end.
    pub(crate) fn exit_code(&self) -> Option<i32> {
        self.exit
    }

    /// Sets the wake hook of the app and of its plugins' platform halves
    /// (`docs/host-contract.md` §3 step 8). A wake already owed calls it at once.
    pub(crate) fn set_wake(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.core.set_wake(wake);
    }

    /// Whether the app is at rest: no frame wanted, no deadline set and no key repeating.
    pub(crate) fn is_at_rest(&self) -> bool {
        !self.arm.is_armed()
            && self.core.next_deadline_ns(&self.accessibility).is_none()
            && !self.shell_input.is_repeating()
    }

    /// Whether the window was closed.
    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    /// Whether the window is suspended: nothing repaints it.
    pub(crate) fn is_suspended(&self) -> bool {
        self.suspended
    }

    /// The window's last accepted size, `None` before any.
    pub(crate) fn viewport(&self) -> Option<Viewport> {
        self.size.last()
    }

    /// Ends everything that is open, with no tap and no fling: a held key, a dead key, the
    /// presses and the scroll. Returns whether a frame is wanted; the caller decides what wakes
    /// the app next.
    pub(crate) fn end_input(&mut self) -> bool {
        self.shell_input.end(&mut self.core)
    }
}

impl<W: SurfaceWindow, I: ShellInput> Drop for Driver<W, I> {
    /// The close path, so the window outlives the render thread however the driver goes: after
    /// the close, a panic that unwinds out of the event loop, or a close a panic cut short.
    fn drop(&mut self) {
        self.close();
    }
}

/// What [`guard_dispatch`] needs of the state a handler runs on: the error log and the close.
pub(crate) trait Guarded {
    /// The log the guard's `panic=` line goes to.
    fn errors(&self) -> Log;
    /// Closes the window after a panic left the app's state untrusted, and ends the event loop
    /// with [`DISPATCH_PANIC_EXIT_CODE`]. Called once per panic; a second call does nothing.
    fn close_after_panic(&mut self);
}

impl<W: SurfaceWindow, I: ShellInput> Guarded for Driver<W, I> {
    fn errors(&self) -> Log {
        self.errors.clone()
    }

    /// A panic's code replaces an earlier one: a close that panics is not a clean exit.
    fn close_after_panic(&mut self) {
        self.exit = Some(DISPATCH_PANIC_EXIT_CODE);
        self.close();
    }
}

/// Runs a handler of the event loop on `state` inside the boundary guard: a panic is logged
/// as `panic=dispatch` (never its message) and closes the window, and does not unwind out. No
/// heap operation without a panic.
pub(crate) fn guard_dispatch<S: Guarded>(state: &mut S, body: impl FnOnce(&mut S)) {
    let errors = state.errors();
    let finished = guard_callback(&*errors, DISPATCH_ENTRY, false, || {
        body(state);
        true
    });
    if !finished {
        // The close runs app code too (the plugin queue's close, the render thread's stop).
        guard_callback(&*errors, DISPATCH_ENTRY, (), || state.close_after_panic());
    }
}

/// Lets go of every request waiting in `core`'s queue ([`drop_request`]).
pub(crate) fn drop_requests(core: &mut HostCore) {
    while let Some((request, _)) = core.next_request() {
        drop_request(request);
    }
}

/// Lets go of a request the host has no service for: the clipboard and the input method. A
/// request left in the queue would stay there, one for each key typed.
fn drop_request(request: PlatformRequest) {
    if let PlatformRequest::Copy { text, .. } = request {
        // It may be a revealed password.
        drop(Zeroizing::new(text));
    }
}

#[cfg(test)]
mod tests;
