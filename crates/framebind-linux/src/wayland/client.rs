//! The Wayland connection, the window and the event loop.
//!
//! Handlers run inside [`guard_dispatch`]: a panic is logged and closes the window, because the
//! app's state is not trusted after it. They decode an event into plain numbers, pass them to the
//! driver and do what it answers. A frame callback is not queued. It sets a flag ([`Ticks`]), and
//! the loop runs the tick.
//!
//! From the first configure until the render thread is joined, only that thread makes requests on
//! the `wl_surface` (see `wayland::frames`). The UI thread uses other objects.
//!
//! The Vulkan surface holds the raw `wl_display` and `wl_surface` pointers, so both must outlive
//! the render thread's backend. The close order in [`State::close_window`] and [`run()`] depends on
//! that.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;

use framebind_core::ButtonLayout;
use framebind_host::AppConfig;
use framebind_host::app_config::{CLOSED_EXIT_CODE, START_REFUSED_EXIT_CODE, WindowIdentity};
use framebind_host::boundary::guard_callback;
use framebind_host::host::Log;
use framebind_host::render_thread::error_kind;
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;
use framebind_render::backend::{RenderBackend, RenderError};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;
use framebind_render::vulkan::VulkanBackend;
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_data_device_manager::WlDataDeviceManager;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::WpCursorShapeDeviceV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::{
    self, Mode, ZxdgToplevelDecorationV1,
};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

use crate::background::{AppMove, Background, PlaceEvent};
use crate::check::read_cpu_ticks;
use crate::dbus::{FIRST_SETTINGS_WAIT, SettingsSlot};
use crate::end_signals::EndSignals;
use crate::event_loop::{DeadlineTimer, Descriptors, SocketStep, TimerSetting, now_ns};
use crate::fonts::system_fonts;
use crate::run::{NO_DEVICE_EXIT_CODE, NO_DISPLAY_EXIT_CODE};
use crate::shell_input::keyboard::KeyboardEvents;
use crate::shell_input::seat::SeatEvents;
use crate::shell_input::text_input::TextInputEvents;
use crate::shell_input::{FIELD_KEYS, LinuxInput};
use crate::wake::WakeLatch;
use crate::wayland::clipboard::client::ClipboardClient;
use crate::wayland::clipboard::{ClipKeeping, keeps_clips};
use crate::wayland::decorations::Decorations;
use crate::wayland::frames::{FrameSource, Ticks, WaylandFrames, wait_for_compositor};
use crate::wayland::scale::WindowScale;
use crate::wayland::scale_client::OutputsClient;
use crate::wayland::seat_client::SeatClient;
use crate::wayland::surface::{WaylandSurface, vulkan_log_line};
use crate::wayland::window::{OnlyWindow, WindowId, is_suspended, window_names};
use framebind_host::driver::check::{CHECK_POLL_MS, CheckRun, CheckStep, check_requested};
use framebind_host::driver::{Configure, Driver, Guarded, UNSCALED, guard_dispatch, start_core};

const NO_DISPLAY_LINE: &str = "start_error=NoDisplay";
/// The kernel refused an `eventfd` or a timer.
const NO_DESCRIPTORS_LINE: &str = "start_error=EventLoop";
const CONNECTION_LOST_LINE: &str = "display_error=ConnectionLost";
/// The compositor keeps a copy of each clip, so revealed secrets cannot be copied.
const NO_SECRET_COPIES_LINE: &str = "limit=secret_copies";
/// How long the close waits, in ms, for the compositor to handle the last clipboard request. It
/// would drop unread requests when the connection ends.
const LAST_REQUEST_WAIT_MS: u32 = 250;

/// The window's Wayland objects. The driver owns them from the first configure on and drops them
/// after the render thread has stopped.
pub(super) struct WaylandWindow {
    surface: WlSurface,
    xdg_surface: XdgSurface,
    toplevel: XdgToplevel,
    decoration: Option<ZxdgToplevelDecorationV1>,
    /// `None` if the compositor lacks the protocol.
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
}

impl SurfaceWindow for WaylandWindow {
    fn same_window(&self, other: &Self) -> bool {
        self.surface.id() == other.surface.id()
    }
}

impl Drop for WaylandWindow {
    /// The protocols require this order: extensions and the toplevel first, then the `xdg_surface`,
    /// then the `wl_surface`.
    fn drop(&mut self) {
        if let Some(viewport) = self.viewport.take() {
            viewport.destroy();
        }
        if let Some(fractional) = self.fractional.take() {
            fractional.destroy();
        }
        if let Some(decoration) = self.decoration.take() {
            decoration.destroy();
        }
        self.toplevel.destroy();
        self.xdg_surface.destroy();
        self.surface.destroy();
    }
}

/// What the event handlers work on.
pub(super) struct State {
    /// First, so it is dropped first.
    pub(super) window: OnlyWindow<WindowState>,
    pub(super) process: ProcessState,
}

pub(super) struct WindowState {
    /// First, so it is dropped first.
    pub(super) driver: Driver<WaylandWindow, LinuxInput>,
    /// The window until the first configure hands it to the driver.
    window: Option<WaylandWindow>,
    pub(super) frames: FrameSource<WaylandFrames>,
    /// Set by the frame callbacks.
    ticks: Arc<Ticks>,
    timer: DeadlineTimer,
    /// The last `xdg_toplevel.configure`, in logical units. Applied at the `xdg_surface.configure`.
    pub(super) pending: Configure,
    pub(super) scale: WindowScale,
    pub(super) decorations: Decorations,
    background: Background,
    pub(super) close_asked: bool,
    /// A second handle for the frame's requests. The driver owns the window's objects.
    pub(super) toplevel: XdgToplevel,
    /// The desktop's `button-layout`. Only a close button until the settings arrive.
    pub(super) buttons: ButtonLayout,
}

/// What exists once per process.
pub(super) struct ProcessState {
    descriptors: Descriptors,
    pub(super) seat: SeatClient,
    pub(super) clipboard: ClipboardClient,
    pub(super) outputs: OutputsClient,
    /// The connection's `wl_display`. The connection outlives this state.
    display: NonNull<c_void>,
    /// Set with `--check`.
    check: Option<CheckRun>,
}

impl WindowState {
    /// Does what the driver answered. Call it after every call into the driver.
    pub(super) fn apply(&mut self, process: &ProcessState, next: NextWake) {
        if next == NextWake::Vsync {
            self.frames.ask(&self.driver.core);
        }
        let setting = self.timer.follow(next);
        if setting != TimerSetting::Keep && process.descriptors.set_timer(setting).is_err() {
            self.timer_refused();
        }
        if let Some(setting) = self.driver.repeat_timer()
            && process.descriptors.set_repeat_timer(setting).is_err()
        {
            self.timer_refused();
        }
        if let Some(change) = self.driver.cursor_change() {
            process.seat.show_cursor(change);
        }
        if let Some(out) = self.driver.text_input_requests() {
            process.seat.text_input.send(out);
        }
        let press = process.seat.last_press();
        self.drain_window_requests(process.seat.wl_seat(), press);
        process.clipboard.carry_out(
            &mut self.driver,
            press,
            process.seat.newest_serial(),
            &process.descriptors,
        );
    }

    /// Moves the app to the background or back if `event` calls for it.
    pub(super) fn placed(&mut self, event: PlaceEvent, process: &ProcessState) {
        // A compositor shows no window without a frame, so an app hidden before its first one would
        // stay hidden.
        if self.window.is_some() {
            return;
        }
        let Some(to) = self.background.happened(event) else {
            return;
        };
        let background = to == AppMove::ToBackground;
        self.frames.set_background(background);
        let next = self.driver.set_background(background, now_ns());
        self.apply(process, next);
        self.ask_masked_tick();
    }

    /// Closes the window after the kernel refused to set a timer.
    fn timer_refused(&mut self) {
        (self.driver.errors())(NO_DESCRIPTORS_LINE);
        self.finish(NO_DISPLAY_EXIT_CODE);
    }

    /// Every way out of a sound app. The masked frame of the driver's `finish` may not wait for a
    /// window that the compositor no longer shows, so the frames are told first.
    fn finish(&mut self, code: i32) {
        self.frames.set_background(true);
        self.driver.finish(code);
    }

    /// Draws the masked frame again for the first few ticks in the background.
    fn masked_tick(&mut self) {
        if self.background.take_masked_tick() {
            self.driver.show_masked_frame();
            self.ask_masked_tick();
        }
    }

    fn ask_masked_tick(&self) {
        if self.background.wants_masked_tick() {
            self.frames.ask(&self.driver.core);
        }
    }

    /// Hands a configure in physical pixels to the driver.
    #[expect(
        unsafe_code,
        reason = "the backend's call: the window outlives the backend (SAFETY below)"
    )]
    pub(super) fn configure(&mut self, configure_px: Configure, process: &ProcessState) {
        let display = process.display;
        let frames = &self.frames;
        let errors = self.driver.errors();
        let made: Result<NextWake, RenderError> = self.driver.configure(
            configure_px,
            now_ns(),
            &mut self.window,
            |window, size, config| {
                // SAFETY: `run` drops the connection behind `display` after the state, and `conn`
                // is declared before the state, so this also holds on an unwind. The driver keeps
                // `window` until the render thread has dropped the backend
                // (`SurfaceSlot::release`), and it is the first field to drop in `WindowState`, as
                // the window is in `State`.
                let backend = unsafe { vulkan_backend(display, window, size, config, &errors) }?;
                Ok(frames.backend(backend, size))
            },
        );
        match made {
            Ok(next) => {
                // A new scale can change the inset.
                if self.frame_to_app() {
                    self.frames.ask(&self.driver.core);
                }
                self.apply(process, next);
            }
            Err(error) => {
                // A fixed word, without the error's code.
                (self.driver.errors())(&format!("render_error={}", error_kind(&error)));
                self.finish(NO_DEVICE_EXIT_CODE);
            }
        }
    }
}

impl State {
    /// Closes the window: masks and wipes the app, clears a sensitive clip while the window still
    /// has the focus that this needs, then closes the driver.
    fn close_window(&mut self) {
        let window = self.window.get_mut();
        window.frames.set_background(true);
        window.driver.set_background(true, now_ns());
        self.clipboard_exit();
        self.window.get_mut().finish(CLOSED_EXIT_CODE);
    }

    fn check_fired(&mut self) {
        let driver = &mut self.window.get_mut().driver;
        let counts = driver.check_counts();
        let Some(check) = self.process.check.as_mut() else {
            return;
        };
        let errors = driver.errors();
        match check.timer_fired(counts, read_cpu_ticks, &*errors) {
            CheckStep::Again { delay_ms } => {
                if self.process.descriptors.set_check_timer(delay_ms).is_err() {
                    self.window.get_mut().timer_refused();
                }
            }
            CheckStep::Finish => self.window.get_mut().finish(CLOSED_EXIT_CODE),
        }
    }
}

impl Guarded for State {
    fn errors(&self) -> Log {
        self.window.get().driver.errors()
    }

    fn close_after_panic(&mut self) {
        // The clipboard first, while the window has the focus. It runs no app code, and a panic
        // there must not keep the window open.
        let errors = self.errors();
        guard_callback(&*errors, "clipboard_exit", (), || self.clipboard_exit());
        self.window.get_mut().driver.close_after_panic();
    }
}

/// A Vulkan backend for `window`. Logs the Vulkan version and the kind of device.
///
/// # Safety `display` is the live `wl_display` of `window`'s connection. It and `window`'s
/// `wl_surface` outlive the returned backend.
#[expect(
    unsafe_code,
    reason = "the caller keeps the display and the window alive (# Safety)"
)]
unsafe fn vulkan_backend(
    display: NonNull<c_void>,
    window: &WaylandWindow,
    size: Size,
    config: &RendererConfig,
    log: &Log,
) -> Result<Box<dyn RenderBackend>, RenderError> {
    // A destroyed proxy reads as null.
    let surface = NonNull::new(window.surface.id().as_ptr().cast::<c_void>())
        .ok_or(RenderError::SurfaceLost)?;
    // SAFETY: the caller guarantees that the display and the surface outlive the backend.
    let surface = unsafe { WaylandSurface::new(display, surface) };
    // SAFETY: as above.
    let backend = unsafe { VulkanBackend::new(&surface, size, config) }?;
    log(&vulkan_log_line(
        backend.vulkan_version(),
        backend.is_cpu_device(),
    ));
    Ok(Box::new(backend))
}

/// Runs the app's window until it closes and returns the exit code. A failure is logged as one
/// fixed line.
pub(crate) fn run(config: AppConfig, errors: &Log) -> i32 {
    let check = check_requested(std::env::args_os()).then(CheckRun::new);
    let Ok(descriptors) = Descriptors::new(check.is_some()) else {
        errors(NO_DESCRIPTORS_LINE);
        return NO_DISPLAY_EXIT_CODE;
    };
    // Started first, so the settings are read while the fonts load.
    let latch = Arc::new(WakeLatch::new(descriptors.wake_signal()));
    let hook = Arc::clone(&latch);
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || hook.wake());
    let signals = EndSignals::take(descriptors.wake_descriptor());
    let settings = SettingsSlot::new(Arc::clone(&wake));
    let mut dbus = crate::dbus::start(Arc::clone(&settings), errors.clone());
    let fonts = match system_fonts(errors) {
        Ok(fonts) => fonts,
        Err(code) => return code,
    };
    let Some((conn, globals, queue)) = connect() else {
        errors(NO_DISPLAY_LINE);
        return NO_DISPLAY_EXIT_CODE;
    };
    let keeping = clip_keeping(&globals, config.accepts_secret_copies_the_desktop_keeps());
    let fling = config.fling_curve();
    let window = WindowChoices {
        identity: config.window_identity(),
        size: signed(config.window_size_dp()),
        smallest: config.min_window_size_dp().map(signed),
        background: Background::new(config.masks_on_focus_loss()),
    };
    let Some(mut core) = start_core(fonts, errors, config) else {
        return START_REFUSED_EXIT_CODE;
    };
    if !keeping.takes_secrets() {
        errors(NO_SECRET_COPIES_LINE);
        // Before the first frame, so no field offers a copy that would be refused.
        core.app_mut().set_secret_copies(false);
    }
    let mut input = LinuxInput::default();
    input.clipboard.set_keeping(keeping);
    let driver = Driver::new(core, fling, FIELD_KEYS, input, errors.clone());
    let Some(mut state) = open_window(&conn, &globals, &queue, driver, descriptors, window) else {
        errors(NO_DISPLAY_LINE);
        return NO_DISPLAY_EXIT_CODE;
    };
    if check.is_some()
        && state
            .process
            .descriptors
            .set_check_timer(CHECK_POLL_MS)
            .is_err()
    {
        errors(NO_DESCRIPTORS_LINE);
        return NO_DISPLAY_EXIT_CODE;
    }
    state.process.check = check;
    state.window.get_mut().driver.set_wake(wake);
    // The first configure draws, so wait a moment for the user's settings.
    settings.wait_first_read(FIRST_SETTINGS_WAIT);
    state.window.get_mut().settings_arrived(&settings);
    let code = run_loop(&conn, queue, &mut state, &latch, &settings, &signals);
    // A signal ends the process from here on. The clipboard and the driver are closed again in case
    // a failure ended the loop before the normal close.
    drop(signals);
    dbus.close();
    guard_dispatch(&mut state, State::clipboard_exit);
    state.window.get_mut().driver.close();
    let _ = conn.flush();
    if state.process.clipboard.has_last_request() {
        wait_for_compositor(&conn, LAST_REQUEST_WAIT_MS);
    }
    drop(state);
    drop(conn);
    code
}

/// `None` without `WAYLAND_DISPLAY`, without `libwayland-client`, or if the first roundtrip fails.
fn connect() -> Option<(Connection, GlobalList, EventQueue<State>)> {
    let conn = Connection::connect_to_env().ok()?;
    let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
    Some((conn, globals, queue))
}

/// Whether the compositor keeps clips. `accepts` is the app's choice to copy secrets anyway.
fn clip_keeping(globals: &GlobalList, accepts: bool) -> ClipKeeping {
    let keeps = globals.contents().with_list(|globals| {
        let interfaces = globals.iter().map(|global| global.interface.as_str());
        keeps_clips(interfaces)
    });
    ClipKeeping::of(keeps, accepts)
}

/// The config holds each side to a size that fits.
fn signed((width, height): (u32, u32)) -> (i32, i32) {
    (width.cast_signed(), height.cast_signed())
}

/// What the app's config says about its window.
struct WindowChoices {
    identity: Option<WindowIdentity>,
    /// In logical units, as the next one.
    size: (i32, i32),
    smallest: Option<(i32, i32)>,
    background: Background,
}

/// Creates the window and the state. `None` if the compositor lacks `wl_compositor` or
/// `xdg_wm_base`.
fn open_window(
    conn: &Connection,
    globals: &GlobalList,
    queue: &EventQueue<State>,
    driver: Driver<WaylandWindow, LinuxInput>,
    descriptors: Descriptors,
    choices: WindowChoices,
) -> Option<State> {
    let qh = queue.handle();
    let display = NonNull::new(conn.backend().display_ptr().cast::<c_void>())?;
    let compositor: WlCompositor = globals.bind(&qh, 1..=6, ()).ok()?;
    // Version 7 adds the `constrained_*` states, which the window's own frame uses.
    let wm_base: XdgWmBase = globals.bind(&qh, 1..=7, ()).ok()?;
    let decorations: Option<ZxdgDecorationManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    let viewporter: Option<WpViewporter> = globals.bind(&qh, 1..=1, ()).ok();
    let fractional: Option<WpFractionalScaleManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    let offered = decorations.is_some();
    let id = WindowId::FIRST;
    let surface = compositor.create_surface(&qh, id);
    let viewport = viewporter
        .as_ref()
        .map(|viewporter| viewporter.get_viewport(&surface, &qh, id));
    // A fractional scale needs the viewport to map the buffer back.
    let fractional = fractional
        .filter(|_| viewport.is_some())
        .map(|manager| manager.get_fractional_scale(&surface, &qh, id));
    let ticks = Arc::new(Ticks::default());
    let frames = WaylandFrames::new(
        conn.clone(),
        surface.clone(),
        viewport.clone(),
        Arc::clone(&ticks),
        descriptors.wake_signal(),
    );
    let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, id);
    let toplevel = xdg_surface.get_toplevel(&qh, id);
    let (title, app_id) = window_names(choices.identity, std::env::current_exe().ok().as_deref());
    toplevel.set_title(title);
    toplevel.set_app_id(app_id);
    if let Some((width, height)) = choices.smallest {
        toplevel.set_min_size(width, height);
    }
    let frame_toplevel = toplevel.clone();
    let decoration = decorations.map(|manager| {
        let decoration = manager.get_toplevel_decoration(&toplevel, &qh, id);
        decoration.set_mode(Mode::ServerSide);
        decoration
    });
    // A first commit without a buffer asks for the first configure. The render thread does not run
    // yet.
    surface.commit();
    let window = WindowState {
        driver,
        frames: FrameSource::new(frames),
        ticks,
        timer: DeadlineTimer::default(),
        window: Some(WaylandWindow {
            surface,
            xdg_surface,
            toplevel,
            decoration,
            viewport,
            fractional,
        }),
        pending: Configure::default(),
        scale: WindowScale::new(viewporter.is_some(), choices.size),
        decorations: Decorations::new(offered),
        background: choices.background,
        close_asked: false,
        toplevel: frame_toplevel,
        buttons: ButtonLayout::CLOSE_ONLY,
    };
    Some(State {
        window: OnlyWindow::new(id, window),
        process: ProcessState {
            clipboard: ClipboardClient::new(globals, &qh, Arc::new(descriptors.wake_signal())),
            outputs: OutputsClient::new(globals, &qh),
            descriptors,
            seat: SeatClient::new(globals, &qh),
            display,
            check: None,
        },
    })
}

/// Runs until the driver has an exit code or the connection fails.
///
/// A dispatch can set the tick's flag, so every path from one leads back to the top before the next
/// wait.
fn run_loop<S: Fn()>(
    conn: &Connection,
    mut queue: EventQueue<State>,
    state: &mut State,
    latch: &WakeLatch<S>,
    settings: &SettingsSlot,
    signals: &EndSignals,
) -> i32 {
    loop {
        if state.window.get().ticks.take() {
            guard_dispatch(state, |state| {
                let window = state.window.get_mut();
                let next = window.driver.tick(now_ns());
                window.apply(&state.process, next);
                window.masked_tick();
            });
        }
        // No short circuit: both flags must be cleared.
        if signals.asked() | std::mem::take(&mut state.window.get_mut().close_asked) {
            guard_dispatch(state, State::close_window);
        }
        if let Some(code) = state.window.get().driver.exit_code() {
            return code;
        }
        let flushed = socket_step(conn.flush());
        if flushed == SocketStep::Failed {
            return lost(state);
        }
        let unsent = flushed == SocketStep::WouldBlock;
        let Some(guard) = queue.prepare_read() else {
            // Events are queued already and must be dispatched before waiting.
            if !dispatch(&mut queue, state) {
                return lost(state);
            }
            continue;
        };
        let descriptors = &state.process.descriptors;
        let Ok(ready) = descriptors.wait(guard.connection_fd(), unsent) else {
            return lost(state);
        };
        if ready.display {
            if socket_step(guard.read().map(drop)) == SocketStep::Failed {
                return lost(state);
            }
        } else {
            drop(guard);
        }
        if !dispatch(&mut queue, state) {
            return lost(state);
        }
        if ready.wake {
            state.process.descriptors.drain_wake();
            guard_dispatch(state, State::paste_arrived);
            if latch.take() {
                guard_dispatch(state, |state| {
                    let window = state.window.get_mut();
                    let changed = window.settings_arrived(settings);
                    if let Some(locked) = settings.take_session_lock() {
                        window.placed(PlaceEvent::SessionLocked(locked), &state.process);
                    }
                    let next = window.driver.wake_after(changed, now_ns());
                    window.apply(&state.process, next);
                });
            }
        }
        if ready.timer {
            state.process.descriptors.drain_timer();
            guard_dispatch(state, |state| {
                let window = state.window.get_mut();
                window.timer.fired();
                let next = window.driver.deadline_reached();
                window.apply(&state.process, next);
            });
        }
        if ready.repeat && state.process.descriptors.drain_repeat() {
            guard_dispatch(state, |state| {
                let window = state.window.get_mut();
                let next = window.driver.key_repeated(now_ns());
                window.apply(&state.process, next);
            });
        }
        if ready.clip && state.process.descriptors.drain_clip() {
            guard_dispatch(state, State::clip_expired);
        }
        if ready.check {
            state.process.descriptors.drain_check();
            guard_dispatch(state, State::check_fired);
        }
    }
}

/// Runs the queued handlers, then reports the pointer's position to the app. False if the
/// connection failed.
fn dispatch(queue: &mut EventQueue<State>, state: &mut State) -> bool {
    let dispatched = queue.dispatch_pending(state).is_ok();
    guard_dispatch(state, |state| {
        let window = state.window.get_mut();
        if let Some(next) = window.driver.settle_hover(now_ns()) {
            window.apply(&state.process, next);
        }
    });
    dispatched
}

fn socket_step(result: Result<(), WaylandError>) -> SocketStep {
    SocketStep::of(result.map_err(|error| match error {
        WaylandError::Io(error) => Some(error.kind()),
        WaylandError::Protocol(_) => None,
    }))
}

/// Closes after a lost connection. Guarded, because the close runs the app's code.
fn lost(state: &mut State) -> i32 {
    guard_dispatch(state, |state| {
        let window = state.window.get_mut();
        (window.driver.errors())(CONNECTION_LOST_LINE);
        window.finish(NO_DISPLAY_EXIT_CODE);
    });
    let code = state.window.get().driver.exit_code();
    code.unwrap_or(NO_DISPLAY_EXIT_CODE)
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    /// Follows seats and outputs that come and go.
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        globals: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            state.output_global(registry, &event, qh);
            if let wl_registry::Event::GlobalRemove { name } = event {
                state.seat_removed(name);
            }
            state.process.seat.take_seat(registry, globals, qh);
        });
    }
}

impl Dispatch<XdgWmBase, ()> for State {
    fn event(
        state: &mut Self,
        wm_base: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {
            if let xdg_wm_base::Event::Ping { serial } = event {
                wm_base.pong(serial);
            }
        });
    }
}

impl Dispatch<XdgSurface, WindowId> for State {
    /// Ends a configure sequence: acknowledges it and applies the toplevel's size and state.
    fn event(
        state: &mut Self,
        xdg_surface: &XdgSurface,
        event: xdg_surface::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            let Some(window) = state.window.find(*id) else {
                return;
            };
            if let xdg_surface::Event::Configure { serial } = event {
                xdg_surface.ack_configure(serial);
                window.frame_configured();
                window.configured(&state.process);
                let suspended = window.pending.suspended;
                window.placed(PlaceEvent::Suspended(suspended), &state.process);
                state.frame_cursor(Some(*id));
            }
        });
    }
}

impl Dispatch<XdgToplevel, WindowId> for State {
    /// Kept until the next `xdg_surface.configure`.
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            let Some(window) = state.window.find(*id) else {
                return;
            };
            match event {
                xdg_toplevel::Event::Configure {
                    width,
                    height,
                    states,
                } => {
                    window.decorations.states_configured(&states);
                    window.pending = Configure {
                        width,
                        height,
                        scale: UNSCALED,
                        suspended: is_suspended(&states),
                    };
                }
                xdg_toplevel::Event::Close => window.close_asked = true,
                xdg_toplevel::Event::WmCapabilities { capabilities } => {
                    window.decorations.capabilities_sent(&capabilities);
                }
                _ => {}
            }
        });
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, WindowId> for State {
    /// Kept until the next `xdg_surface.configure`.
    fn event(
        state: &mut Self,
        _: &ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            let Some(window) = state.window.find(*id) else {
                return;
            };
            if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event {
                window.decorations.mode_answered(mode.into());
            }
        });
    }
}

/// Implements [`Dispatch`] for objects that have no events.
macro_rules! no_events {
    ($($object:ty: $data:ty),+ $(,)?) => {$(
        impl Dispatch<$object, $data> for State {
            fn event(
                _: &mut Self,
                _: &$object,
                _: <$object as Proxy>::Event,
                _: &$data,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )+};
}

no_events!(
    WlCompositor: (),
    WlDataDeviceManager: (),
    WpCursorShapeDeviceV1: (),
    WpCursorShapeManagerV1: (),
    WpFractionalScaleManagerV1: (),
    WpViewport: WindowId,
    WpViewporter: (),
    ZwpTextInputManagerV3: (),
    ZxdgDecorationManagerV1: (),
);
