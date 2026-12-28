//! The driver between a desktop window and the app. It takes what the shell decoded from the OS
//! (sizes, ticks, timers, wakes) as plain numbers, runs the app, and answers what the shell does
//! next with its frame source and timer ([`NextWake`]). It holds no OS object, so its tests run on
//! every system with a fake backend.
//!
//! The first configure makes the backend and draws a frame at once, since a compositor need not
//! send ticks to a surface that has shown nothing. Every other frame is drawn on a tick. A present
//! can block without a limit while a window is hidden (Mesa's FIFO on Wayland), and the close waits
//! for the render thread, so a hidden window must never present twice.
//!
//! Run every handler that the OS calls through a guard such as [`guard_dispatch`]: a panic then
//! closes the window and does not unwind into the OS.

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

/// The exit code after a panic in a handler of the event loop. It is Rust's own for a panicking
/// main thread.
pub const DISPATCH_PANIC_EXIT_CODE: i32 = 101;

/// Logged as `panic=dispatch`.
const DISPATCH_ENTRY: &str = "dispatch";

/// A renderer that a desktop host can start with. A lab run names one with the key `backend`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendChoice {
    /// Direct3D 11 on the GPU (`backend=d3d11`).
    Direct3D11,
    /// Vulkan (`backend=vulkan`).
    Vulkan,
    /// Direct3D 11 on WARP, the software renderer of Windows (`backend=warp`).
    Warp,
}

/// The scale when a surface pixel is a physical pixel, as on a Wayland compositor without
/// `wp_viewporter`.
pub const UNSCALED: f32 = 1.0;

/// Builds the app of a desktop `config`. After a panic it logs a fixed line and returns `None`
/// ([`init_guarded`]). A call on a plugin channel without a platform half is answered `Missing`,
/// since nothing on a desktop drains the queue.
///
/// It installs the picture decoder from `config` and the readers for files and for the program's
/// `assets` folder before the first frame. Without a decoder a picture file is `Unavailable`.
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

/// The input state that a desktop shell keeps for a window: open presses, a held key, a dead key.
pub trait ShellInput {
    /// Ends everything that is open, without a tap or a fling, then does what
    /// [`ShellInput::after_app_call`] does. True if a frame is wanted.
    fn end(&mut self, core: &mut HostCore) -> bool;
    /// Runs after every call into the app, also after a frame. True if a frame is wanted.
    fn after_app_call(&mut self, core: &mut HostCore) -> bool;
    /// Whether a held key repeats, so that the app is not at rest.
    fn is_repeating(&self) -> bool;
}

/// The app in its window. `W` is the shell's window, which is dropped only after the render thread
/// has stopped. `I` is the shell's input and `A` its accessibility adapter.
pub struct Driver<W: SurfaceWindow, I: ShellInput, A: AccessibilitySync = NoAccessibility> {
    pub core: HostCore,
    /// The shell's input over the window.
    pub shell_input: I,
    surface: SurfaceSlot<W>,
    arm: VsyncArm,
    size: WindowSize,
    suspended: bool,
    empty_ticks: u64,
    /// Kept, since `HostCore::config` sets these together with the scale.
    settings: TextSettings,
    /// The shell's accessibility adapter.
    pub accessibility: A,
    errors: Log,
    closed: bool,
    exit: Option<i32>,
}

impl<W: SurfaceWindow, I: ShellInput> Driver<W, I> {
    /// A driver without an accessibility adapter. See [`Driver::with_accessibility`].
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
    /// A driver for `core`'s app. It has no window until its first configure. `errors` receives the
    /// lines about caught panics. Desktops have no scroller of their own, so `fling` runs in the
    /// framework ([`HostCore::run_own_flings`]).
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

    #[cfg(test)]
    pub(crate) fn size(&self) -> Option<Size> {
        let viewport = self.size.last().filter(|_| self.surface.is_attached())?;
        Some(Size {
            w: viewport.width_px,
            h: viewport.height_px,
        })
    }

    /// Applies a configure. `now_ns` is on the frame clock.
    ///
    /// The first one takes `window`, attaches the backend from `make` and draws a frame at once. If
    /// `make` fails, its error is returned and the window is dropped. A later one resizes, and the
    /// next tick draws. A window that becomes suspended ends the open input and cancels the timer.
    /// An unchanged or invalid size does nothing.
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

    /// A tick of the frame source. Draws a frame if the source was armed and the window is not
    /// suspended.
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

    /// How many ticks drew nothing, each a needless wake of the process.
    pub fn empty_ticks(&self) -> u64 {
        self.empty_ticks
    }

    /// The numbers for the check run (`check`).
    pub fn check_counts(&self) -> CheckCounts {
        CheckCounts {
            presented: self.core.presented_frames(),
            submitted: self.core.submitted_frames(),
            empty_ticks: self.empty_ticks,
            at_rest: self.is_at_rest(),
        }
    }

    /// The deadline timer fired.
    pub fn deadline_reached(&mut self) -> NextWake {
        if self.closed || self.suspended {
            return NextWake::Unchanged;
        }
        self.arm.deadline_reached()
    }

    /// Delivers waiting plugin replies, events and `ui_channel` values, and asks for a frame if any
    /// ran.
    pub fn wake(&mut self, now_ns: i64) -> NextWake {
        self.wake_after(false, now_ns)
    }

    /// [`Driver::wake`] after the shell itself told the app something. `told` says whether that
    /// wants a frame.
    pub fn wake_after(&mut self, told: bool, now_ns: i64) -> NextWake {
        if self.closed {
            return NextWake::Unchanged;
        }
        let ran = self.core.deliver_plugin();
        self.input(ran | told, now_ns)
    }

    /// Sets the system's font scale and dark setting. True if they changed.
    pub fn set_text_settings(&mut self, font_scale: f32, dark: bool) -> bool {
        self.settings.font_scale = font_scale;
        self.settings.dark = dark;
        self.send_config(self.core.density())
    }

    /// Call after any call into the app that is not a frame. `wanted` says whether it wanted one.
    /// Does nothing before the first configure and while suspended, since both are followed by a
    /// frame.
    pub fn input(&mut self, wanted: bool, now_ns: i64) -> NextWake {
        let wanted = self.shell_input.after_app_call(&mut self.core) | wanted;
        if self.closed || self.suspended || !self.surface.is_attached() {
            return NextWake::Unchanged;
        }
        let deadline_ns = self.core.next_deadline_ns(&self.accessibility);
        self.arm.after_input(wanted, deadline_ns, now_ns)
    }

    /// Applies a new scale, together with the text settings as they were.
    fn rescale(&mut self, scale: f32) {
        if scale != self.core.density() {
            self.send_config(scale);
        }
    }

    fn send_config(&mut self, scale: f32) -> bool {
        let TextSettings {
            font_scale,
            font_weight_adjustment,
            dark,
        } = self.settings;
        self.core
            .config(scale, font_scale, font_weight_adjustment, dark, |_, _| {})
    }

    /// Moves the app to the background or back, as `HostCore::foreground` does. The shell suspends
    /// the window separately, with a configure.
    pub fn foreground(&mut self, foreground: bool) {
        if !self.closed {
            self.core.foreground(foreground, &mut self.accessibility);
        }
    }

    /// Moves the app to the background or back in one step, for a shell that learns of it apart
    /// from a configure, or when the session is locked. On the way there the open input ends, the
    /// app is masked and wiped, and the timer is cancelled. On the return the app asks for a tick.
    ///
    /// The masked frame is presented without a tick. If presents can block for a hidden window
    /// (Wayland), the shell's backend has to handle that.
    pub fn set_background(&mut self, background: bool, now_ns: i64) -> NextWake {
        if self.closed || self.suspended == background {
            return NextWake::Unchanged;
        }
        self.suspended = background;
        if background {
            // This runs app code. Its panic must not skip the wipe, which the close would not
            // repeat for a suspended window.
            let ended = catch_unwind(AssertUnwindSafe(|| self.end_input()));
            self.foreground(false);
            if let Err(panic) = ended {
                resume_unwind(panic);
            }
            // Passes on what the app requested as it left.
            self.shell_input.after_app_call(&mut self.core);
            return NextWake::Nothing;
        }
        self.core.repaint_unseen_frame();
        self.foreground(true);
        self.input(true, now_ns)
    }

    /// Draws the background's masked frame again ([`HostCore::show_masked_frame`]), for a window
    /// that did not take it or whose other buffers may hold an older frame. Does nothing in the
    /// foreground.
    pub fn show_masked_frame(&mut self) {
        if !self.closed && self.suspended {
            self.core.show_masked_frame(&mut self.accessibility);
        }
    }

    fn draw(&mut self, now_ns: i64) -> NextWake {
        let drawn = self.core.frame(now_ns, &mut self.accessibility);
        let wanted = self.shell_input.after_app_call(&mut self.core) | drawn;
        let deadline_ns = self.core.next_deadline_ns(&self.accessibility);
        self.arm.after_frame(wanted, deadline_ns, now_ns)
    }

    /// Closes everything once, in this order: the plugins ([`HostCore::close_plugins`]), the render
    /// thread with its backend, and then the window, whose handle a half's `close()` may need. The
    /// shell drops its own objects afterwards.
    pub fn close(&mut self) {
        if !std::mem::replace(&mut self.closed, true) {
            self.core.close_plugins();
        }
        // Also on a second call: the first may have been cut short by a panic.
        self.surface.release(&mut self.core);
    }

    /// Moves the app to the background, gives it its last call ([`HostCore::window_closes`]),
    /// closes the window and ends the event loop with `code`. The first code wins. It is set before
    /// app code runs, so a panic there does not lose it.
    ///
    /// Many apps save as they leave the foreground, and the masked frame hides their secrets, so
    /// every way out goes through both.
    pub fn finish(&mut self, code: i32) {
        self.exit.get_or_insert(code);
        if !self.closed {
            // The way to the background does not read the time.
            self.set_background(true, 0);
            self.end_input();
            self.core.window_closes();
        }
        self.close();
    }

    /// The process's exit code, once the event loop has to end.
    pub fn exit_code(&self) -> Option<i32> {
        self.exit
    }

    /// Sets the wake hook of the app and its plugins. If a wake is owed already, it is called at
    /// once.
    pub fn set_wake(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.core.set_wake(wake);
    }

    /// Whether no frame is wanted, no deadline is set and no key repeats.
    pub fn is_at_rest(&self) -> bool {
        !self.arm.is_armed()
            && self.core.next_deadline_ns(&self.accessibility).is_none()
            && !self.shell_input.is_repeating()
    }

    /// Whether the window was closed.
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Whether the window is suspended.
    pub fn is_suspended(&self) -> bool {
        self.suspended
    }

    /// The window's last accepted size.
    pub fn viewport(&self) -> Option<Viewport> {
        self.size.last()
    }

    /// Ends all open input without a tap or a fling. Returns whether a frame is wanted.
    pub fn end_input(&mut self) -> bool {
        self.shell_input.end(&mut self.core)
    }
}

impl<W: SurfaceWindow, I: ShellInput, A: AccessibilitySync> Drop for Driver<W, I, A> {
    /// Closes, so that the window outlives the render thread even after a panic.
    fn drop(&mut self) {
        self.close();
    }
}

/// Starts with the same values as `HostCore`.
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

/// The state that [`guard_dispatch`] runs a handler on.
pub trait Guarded {
    /// Receives the guard's `panic=` line.
    fn errors(&self) -> Log;
    /// Closes the window after a panic, since the app's state cannot be trusted any more, and ends
    /// the event loop with [`DISPATCH_PANIC_EXIT_CODE`].
    fn close_after_panic(&mut self);
}

impl<W: SurfaceWindow, I: ShellInput, A: AccessibilitySync> Guarded for Driver<W, I, A> {
    fn errors(&self) -> Log {
        self.errors.clone()
    }

    /// Replaces an earlier code: a close that panics is not a clean exit.
    fn close_after_panic(&mut self) {
        self.exit = Some(DISPATCH_PANIC_EXIT_CODE);
        self.close();
    }
}

/// Runs a handler of the event loop. A panic is logged as `panic=dispatch`, without its message,
/// and closes the window.
pub fn guard_dispatch<S: Guarded>(state: &mut S, body: impl FnOnce(&mut S)) {
    let errors = state.errors();
    let finished = guard_callback(&*errors, DISPATCH_ENTRY, false, || {
        body(state);
        true
    });
    if !finished {
        // The close runs app code too.
        guard_callback(&*errors, DISPATCH_ENTRY, (), || state.close_after_panic());
    }
}

/// Drops every request in `core`'s queue ([`drop_request`]).
pub fn drop_requests(core: &mut HostCore) {
    while let Some((request, _)) = core.next_request() {
        drop_request(request);
    }
}

/// Drops a request that the host has no service for, and wipes the text of a copy, a link or a
/// share. Requests that are not taken would pile up in the queue.
pub fn drop_request(request: PlatformRequest) {
    match request {
        // A copy may be a password, and a link can carry a token.
        PlatformRequest::Copy { text, .. }
        | PlatformRequest::OpenUrl { url: text }
        | PlatformRequest::ShareText { text } => drop(Zeroizing::new(text)),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
