//! The driver between a desktop window and the app: it takes what the shell decoded from the
//! OS (a configure's size and scale, a frame tick, the deadline timer, a wake) as plain numbers,
//! runs the app, and answers what the shell does next with its frame source and its timer
//! ([`NextWake`]). It holds no OS object of its own: the shell's window is the `W` of its surface
//! slot, so the driver's tests run on any machine with the fake backend.
//!
//! What it owns:
//! - the app, in [`HostCore`], with the control density set to [`Density::Compact`],
//!   and the field keys the shell names ([`FieldKeyRules`]);
//! - the arming of the frame source ([`VsyncArm`]): a tick draws only when a frame was wanted
//!   (`docs/host-contract.md` §3);
//! - the size step (`WindowSize`), the scale the app lays out at, and the surface slot, whose
//!   first configure makes the backend and draws the first frame at once: a compositor need not
//!   tick a surface that has shown no frame (Wayland's frame callback), and a shell may wait for
//!   that frame before it shows the window. It is the one frame no tick draws. A later configure only
//!   sets the size and asks for a tick, because a present that waits for the compositor (Mesa's
//!   FIFO on Wayland) can wait with no limit for a hidden window: a window that presented twice
//!   while hidden would hold the render thread, and the close waits for that thread;
//! - whether the window is suspended (hidden, minimised, or on an output that is off, as the
//!   shell reads it): then nothing is drawn and no tick is asked for until it is shown again;
//! - the shell's input over the window ([`ShellInput`]): what is open of it ends with the
//!   window's suspension and its close;
//! - the close path ([`Driver::close`]): the plugin queue and the plugins' platform halves closed,
//!   with a bounded wait for the halves ([`HostCore::close_plugins`]), the render thread stopped,
//!   then the window dropped, in that order, once; and the process's exit code
//!   ([`Driver::finish`]).
//!
//! Every handler the shell runs for the OS goes through a guard ([`guard_dispatch`], or the
//! shell's own), so a panic in it is logged, closes the window once, and never unwinds into the
//! OS's C code.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
#[cfg(any(unix, windows))]
use std::sync::Arc;

use crate::AppConfig;
#[cfg(any(unix, windows))]
use crate::assets::FolderAssets;
use crate::boundary::guard_callback;
#[cfg(any(unix, windows))]
use crate::files::HostFiles;
use crate::host::init::init_guarded;
use crate::host::viewport::Viewport;
use crate::host::{AccessibilitySync, HostCore, Log, NoAccessibility};
use crate::plugin_halves::ShellPlugins;
use crate::surface::{SurfaceSlot, SurfaceWindow};
use crate::vsync_arm::{NextWake, VsyncArm};
use framebind_core::image::Zeroizing;
use framebind_core::{Density, FieldKeyRules, FlingCurve, PlatformRequest};
use framebind_render::backend::RenderBackend;
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;
use framebind_text::FontCollection;

use check::CheckCounts;
pub use window_size::{Configure, DEFAULT_HEIGHT_DP, DEFAULT_WIDTH_DP};
use window_size::{Configured, WindowSize};

pub mod check;
#[cfg(any(test, feature = "lab"))]
pub mod lab_channel;
pub mod testing;
mod window_size;

/// The exit code after a panic in a handler of the event loop closed the window: Rust's own
/// code for a process whose main thread panicked.
pub const DISPATCH_PANIC_EXIT_CODE: i32 = 101;

/// The entry name a panic in a handler of the event loop logs: `panic=dispatch`.
const DISPATCH_ENTRY: &str = "dispatch";

/// A renderer a desktop host starts with, for the Windows host's backend order. A
/// lab run names one with the key `backend`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendChoice {
    /// Direct3D 11 on the GPU (`backend=d3d11`).
    Direct3D11,
    /// Vulkan (`backend=vulkan`).
    Vulkan,
    /// Direct3D 11 on WARP, the software renderer of Windows (`backend=warp`).
    Warp,
}

/// The scale of a window whose surface pixel is a physical pixel: Wayland's on a compositor
/// without `wp_viewporter`, which gives the host no way to map a larger buffer back.
pub const UNSCALED: f32 = 1.0;

/// The core of a desktop's `config` with `fonts`, or `None` after the fixed line of an app whose
/// build panicked ([`init_guarded`]). Nothing on a desktop drains the plugin queue, so a call on a
/// channel with no platform half is answered `Missing` at once ([`ShellPlugins::None`]).
///
/// The app has its picture ports before its first frame: the decoder the host put into `config`,
/// or none, with which a picture file is `Unavailable`; the reader of files; and the reader of the
/// program's own `assets` folder, which on Linux is found by the app id of `config`'s window
/// identity for a program in a folder named `bin`.
pub fn start_core(fonts: FontCollection, errors: &Log, mut config: AppConfig) -> Option<HostCore> {
    let decoder = config.take_image_decoder();
    #[cfg(any(unix, windows))]
    let app_id = config
        .window_identity()
        .map_or("", |identity| identity.app_id());
    let mut core = init_guarded(errors, || {
        HostCore::with_shell_plugins(fonts, errors.clone(), config, ShellPlugins::None)
    })?;
    let app = core.app_mut();
    app.set_image_decoder(decoder);
    #[cfg(any(unix, windows))]
    {
        app.set_file_reader(Some(Arc::new(HostFiles::new())));
        app.set_asset_reader(Some(Arc::new(FolderAssets::of_program(app_id))));
    }
    Some(core)
}

/// What a desktop shell keeps of one window's input beside the driver: the presses, the held key
/// and the dead key that are open, and how it takes the app's platform requests. The shell makes
/// it and hands it to [`Driver::new`].
pub trait ShellInput {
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
/// after the render thread has stopped; `I` is the shell's input over it; `A` is the shell's
/// accessibility adapter, none by default.
pub struct Driver<W: SurfaceWindow, I: ShellInput, A: AccessibilitySync = NoAccessibility> {
    pub core: HostCore,
    /// The shell's input over the window.
    pub shell_input: I,
    surface: SurfaceSlot<W>,
    arm: VsyncArm,
    size: WindowSize,
    suspended: bool,
    /// The ticks that handed no frame to the renderer.
    empty_ticks: u64,
    /// What the app was last told of the system's text settings, which a new scale repeats.
    settings: TextSettings,
    /// The shell's accessibility adapter, which the core hands its tree changes to.
    pub accessibility: A,
    errors: Log,
    closed: bool,
    /// The process's exit code once the event loop is to end.
    exit: Option<i32>,
}

impl<W: SurfaceWindow, I: ShellInput> Driver<W, I> {
    /// The driver of `core`'s app over the shell's `input`, with no accessibility adapter
    /// ([`Driver::with_accessibility`] has the rest).
    pub fn new(
        core: HostCore,
        fling: FlingCurve,
        field_keys: FieldKeyRules,
        input: I,
        errors: Log,
    ) -> Driver<W, I> {
        Driver::with_accessibility(core, fling, field_keys, input, errors, NoAccessibility)
    }
}

impl<W: SurfaceWindow, I: ShellInput, A: AccessibilitySync> Driver<W, I, A> {
    /// The driver of `core`'s app over the shell's `input` and `accessibility` adapter, with no
    /// window before its first configure; `errors` takes the guard's lines. It sets the desktop's control density, the
    /// fling of an app that chose `fling` ([`HostCore::run_own_flings`]: the desktops have no
    /// scroller of their own) and what keys do in a field on the shell's platform (`field_keys`)
    /// before the first frame.
    pub fn with_accessibility(
        mut core: HostCore,
        fling: FlingCurve,
        field_keys: FieldKeyRules,
        input: I,
        errors: Log,
        accessibility: A,
    ) -> Driver<W, I, A> {
        core.control_density(Density::Compact);
        core.run_own_flings(fling);
        core.field_key_rules(field_keys);
        Driver {
            core,
            shell_input: input,
            surface: SurfaceSlot::default(),
            arm: VsyncArm::new(),
            size: WindowSize::default(),
            suspended: false,
            empty_ticks: 0,
            settings: TextSettings::default(),
            accessibility,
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
    /// or scale resizes, and the next tick draws it (module docs), also when it came while the
    /// window was suspended. A new scale reaches the app before the size, so it lays out once. A
    /// window that becomes suspended ends the input that is open and cancels the timer. A refused
    /// size, or the same size and state again, changes nothing and allocates nothing. A failed
    /// `make` returns its error with nothing attached and the window dropped.
    pub fn configure<E>(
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
            self.size.configure(asked.width, asked.height, asked.scale)
        {
            self.rescale(viewport.scale);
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
    pub fn tick(&mut self, now_ns: i64) -> NextWake {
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
    pub fn empty_ticks(&self) -> u64 {
        self.empty_ticks
    }

    /// What the check run reads when its timer fires (`check`).
    pub fn check_counts(&self) -> CheckCounts {
        CheckCounts {
            presented: self.core.presented_frames(),
            submitted: self.core.submitted_frames(),
            empty_ticks: self.empty_ticks,
            at_rest: self.is_at_rest(),
        }
    }

    /// The deadline timer fired: one tick asked for, or nothing new.
    pub fn deadline_reached(&mut self) -> NextWake {
        if self.closed || self.suspended {
            return NextWake::Unchanged;
        }
        self.arm.deadline_reached()
    }

    /// A wake at `now_ns`: the plugin replies, events and `ui_channel` values waiting for the UI
    /// thread are delivered, and a frame is asked for when one ran.
    pub fn wake(&mut self, now_ns: i64) -> NextWake {
        self.wake_after(false, now_ns)
    }

    /// [`Driver::wake`] after the shell told the app something of its own at the same wake (the
    /// system's settings): `told` is whether that wants a frame, and one answer covers both.
    pub fn wake_after(&mut self, told: bool, now_ns: i64) -> NextWake {
        if self.closed {
            return NextWake::Unchanged;
        }
        let ran = self.core.deliver_plugin();
        self.input(ran | told, now_ns)
    }

    /// The system's text settings: the font scale and the dark setting, told to the app at the
    /// scale it lays out at and kept, so a later scale repeats them. True when the app's changed.
    pub fn set_text_settings(&mut self, font_scale: f32, dark: bool) -> bool {
        self.settings.font_scale = font_scale;
        self.settings.dark = dark;
        let TextSettings {
            font_scale,
            font_weight_adjustment,
            dark,
        } = self.settings;
        let density = self.core.density();
        self.core
            .config(density, font_scale, font_weight_adjustment, dark, |_, _| {})
    }

    /// What wakes the app next after a call into it that is not a frame, from whether it wanted
    /// a frame. Before the window has a surface nothing is asked: the first configure draws.
    /// Nor while it is suspended: the return asks for a tick.
    pub fn input(&mut self, wanted: bool, now_ns: i64) -> NextWake {
        let wanted = self.shell_input.after_app_call(&mut self.core) | wanted;
        if self.closed || self.suspended || !self.surface.is_attached() {
            return NextWake::Unchanged;
        }
        let deadline_ns = self.core.next_deadline_ns(&self.accessibility);
        self.arm.after_input(wanted, deadline_ns, now_ns)
    }

    /// Tells the app `scale` when it is not the one it lays out at: with the system's text
    /// settings as they were, since `HostCore::config` sets them together. A scale of
    /// [`UNSCALED`] for an app that has it makes no call.
    fn rescale(&mut self, scale: f32) {
        if scale == self.core.density() {
            return;
        }
        let TextSettings {
            font_scale,
            font_weight_adjustment,
            dark,
        } = self.settings;
        self.core
            .config(scale, font_scale, font_weight_adjustment, dark, |_, _| {});
    }

    /// The app goes to the background (`foreground` false: masked, its text wiped, as
    /// `HostCore::foreground` does) or comes back. The shell suspends the window beside it with
    /// a configure: this draws no tick of its own.
    pub fn foreground(&mut self, foreground: bool) {
        if !self.closed {
            self.core.foreground(foreground, &mut self.accessibility);
        }
    }

    /// The app goes to the background (`background` true), its window hidden, or comes back, at
    /// `now_ns`: one step for a shell whose window tells the driver so beside its size, and for a
    /// lock of the session, which changes no window. On the way there the open input ends, the
    /// window counts as suspended, the app is masked and wiped ([`Driver::foreground`]) and the
    /// timer is cancelled; on the return the app asks for a tick, which lays it out again. A
    /// second call for the place the app is in changes nothing.
    ///
    /// The masked frame and the renderer's purge go to the render thread in this call, and no tick
    /// is behind them. A shell whose presents can wait for a window nobody is shown (Wayland) sees
    /// to that in its backend.
    pub fn set_background(&mut self, background: bool, now_ns: i64) -> NextWake {
        if self.closed || self.suspended == background {
            return NextWake::Unchanged;
        }
        self.suspended = background;
        if background {
            // The end of the open input runs app code: its panic must not skip the wipe, and the
            // close after it finds the window suspended and wipes no more.
            let ended = catch_unwind(AssertUnwindSafe(|| self.end_input()));
            self.foreground(false);
            if let Err(panic) = ended {
                resume_unwind(panic);
            }
            // What the app asked for as it left goes to the shell with the rest.
            self.shell_input.after_app_call(&mut self.core);
            return NextWake::Nothing;
        }
        self.core.repaint_unseen_frame();
        self.foreground(true);
        self.input(true, now_ns)
    }

    /// The masked frame of the background once more ([`HostCore::show_masked_frame`]), for a
    /// shell whose window did not take it at the move, or whose other buffers may still hold an
    /// older frame. Nothing in the foreground.
    pub fn show_masked_frame(&mut self) {
        if !self.closed && self.suspended {
            self.core.show_masked_frame(&mut self.accessibility);
        }
    }

    /// One frame at `now_ns`, and what wakes the app after it.
    fn draw(&mut self, now_ns: i64) -> NextWake {
        let drawn = self.core.frame(now_ns, &mut self.accessibility);
        let wanted = self.shell_input.after_app_call(&mut self.core) | drawn;
        let deadline_ns = self.core.next_deadline_ns(&self.accessibility);
        self.arm.after_frame(wanted, deadline_ns, now_ns)
    }

    /// The close path, once: the plugins are closed (calls in flight end with `HostGone`, and
    /// each platform half's `close()` has returned or its bounded wait ended:
    /// [`HostCore::close_plugins`]), the render thread stops and drops the backend, and only then
    /// the window goes, since a half's `close()` can need its handle. The shell drops its own
    /// objects and the connection after this returns.
    pub fn close(&mut self) {
        if !std::mem::replace(&mut self.closed, true) {
            self.core.close_plugins();
        }
        // Again on a second call: a no-op after a release that finished, and the release itself
        // after a first close that a panic cut short.
        self.surface.release(&mut self.core);
    }

    /// Ends the event loop with `code`, the input that is open and the window, in that order.
    /// The first code given wins, and it is set before app code runs, so a panic there does not
    /// lose it.
    pub fn finish(&mut self, code: i32) {
        self.exit.get_or_insert(code);
        if !self.closed {
            self.end_input();
        }
        self.close();
    }

    /// The process's exit code once the event loop is to end.
    pub fn exit_code(&self) -> Option<i32> {
        self.exit
    }

    /// Sets the wake hook of the app and of its plugins' platform halves
    /// (`docs/host-contract.md` §3 step 8). A wake already owed calls it at once.
    pub fn set_wake(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.core.set_wake(wake);
    }

    /// Whether the app is at rest: no frame wanted, no deadline set and no key repeating.
    pub fn is_at_rest(&self) -> bool {
        !self.arm.is_armed()
            && self.core.next_deadline_ns(&self.accessibility).is_none()
            && !self.shell_input.is_repeating()
    }

    /// Whether the window was closed.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Whether the window is suspended: nothing repaints it.
    pub fn is_suspended(&self) -> bool {
        self.suspended
    }

    /// The window's last accepted size, `None` before any.
    pub fn viewport(&self) -> Option<Viewport> {
        self.size.last()
    }

    /// Ends everything that is open, with no tap and no fling: a held key, a dead key, the
    /// presses and the scroll. Returns whether a frame is wanted; the caller decides what wakes
    /// the app next.
    pub fn end_input(&mut self) -> bool {
        self.shell_input.end(&mut self.core)
    }
}

impl<W: SurfaceWindow, I: ShellInput, A: AccessibilitySync> Drop for Driver<W, I, A> {
    /// The close path, so the window outlives the render thread however the driver goes: after
    /// the close, a panic that unwinds out of the event loop, or a close a panic cut short.
    fn drop(&mut self) {
        self.close();
    }
}

/// The system's text settings as `HostCore::config` takes them beside the scale, at the values
/// `HostCore::new` starts with until the shell sets them ([`Driver::set_text_settings`]).
#[derive(Clone, Copy, Debug)]
struct TextSettings {
    font_scale: f32,
    font_weight_adjustment: i32,
    dark: bool,
}

impl Default for TextSettings {
    fn default() -> TextSettings {
        TextSettings {
            font_scale: 1.0,
            font_weight_adjustment: 0,
            dark: false,
        }
    }
}

/// What [`guard_dispatch`] needs of the state a handler runs on: the error log and the close.
pub trait Guarded {
    /// The log the guard's `panic=` line goes to.
    fn errors(&self) -> Log;
    /// Closes the window after a panic left the app's state untrusted, and ends the event loop
    /// with [`DISPATCH_PANIC_EXIT_CODE`]. Called once per panic; a second call does nothing.
    fn close_after_panic(&mut self);
}

impl<W: SurfaceWindow, I: ShellInput, A: AccessibilitySync> Guarded for Driver<W, I, A> {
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
pub fn guard_dispatch<S: Guarded>(state: &mut S, body: impl FnOnce(&mut S)) {
    let errors = state.errors();
    let finished = guard_callback(&*errors, DISPATCH_ENTRY, false, || {
        body(state);
        true
    });
    if !finished {
        // The close runs app code too (the plugins' close, the render thread's stop).
        guard_callback(&*errors, DISPATCH_ENTRY, (), || state.close_after_panic());
    }
}

/// Lets go of every request waiting in `core`'s queue (`drop_request`).
pub fn drop_requests(core: &mut HostCore) {
    while let Some((request, _)) = core.next_request() {
        drop_request(request);
    }
}

/// Lets go of a request the host has no service for: on Windows every request, the clipboard's
/// and the input method's among them; on Linux what the text input and the clipboard did not
/// take. A request left in the queue would stay there, one for each key typed. The text of a
/// copy, a link and a share is wiped, as core wipes a request nobody took.
pub fn drop_request(request: PlatformRequest) {
    match request {
        // A copy may be a revealed password, and a link can carry a token.
        PlatformRequest::Copy { text, .. }
        | PlatformRequest::OpenUrl { url: text }
        | PlatformRequest::ShareText { text } => drop(Zeroizing::new(text)),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
