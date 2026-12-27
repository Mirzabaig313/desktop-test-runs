//! The Wayland client: the connection through `libwayland-client` (loaded at run time), the
//! window (`wl_compositor`, `xdg_wm_base`, an `xdg_toplevel`, and server-side decorations where
//! `zxdg_decoration_manager_v1` offers them, the app's own frame elsewhere: `decoration_client`),
//! and the event loop that runs them with the driver.
//!
//! Every `Dispatch::event` body runs inside [`guard_dispatch`]: a panic in
//! one is logged and closes the window, since the app's state is not trusted after it.
//! `libwayland-client`'s C dispatcher only queues the events; `EventQueue::dispatch_pending`
//! runs the bodies from Rust. Each decodes its event into plain numbers and hands them to the
//! driver, then carries out the driver's answer: one tick asked of the frame source, or the
//! deadline timer set or cancelled. A frame callback's `done` is the one event that is not
//! queued: it sets a flag ([`Ticks`]), and the loop runs the tick inside the same guard.
//!
//! From the first configure until the render thread is joined, that thread alone makes requests
//! on the `wl_surface` (`wayland::frames` has the rule and why). What this file sends from the
//! UI thread meanwhile goes to other objects: `pong`, and `ack_configure`, which is sent before
//! the packet of its size is handed over.
//!
//! What the handlers run on ([`State`]) is in two parts: [`WindowState`], what belongs to the
//! window, and [`ProcessState`], the loop's descriptors, the display, the seat (its handlers are
//! in `seat_client`), the clipboard's objects (`clipboard::client`), the outputs
//! (`scale_client`, which also has the surface's events and the window's scale) and the check
//! run. The window's objects carry its [`WindowId`] as their user data, so a handler finds the
//! window its event is for ([`OnlyWindow::find`]), and an event for an id the process does not
//! have is dropped.
//!
//! The app's place follows the compositor's `suspended`, the keyboard's focus and the session's
//! lock (`crate::background`): [`WindowState::placed`] takes what happened and carries a move out.
//!
//! The close path, in this order ([`State::close_window`], for the compositor's close, the window's
//! own button, `SIGTERM` and `SIGINT`): the app goes to the background, masked and wiped; the
//! clipboard clears a sensitive clip still ours and wipes every clip's text, while the window still
//! has the focus a compositor asks for; the driver closes the plugins (a bounded wait for their
//! platform halves), stops the render thread and drops the window's objects (`Driver::finish`).
//! Then the loop has ended: the signals have their default action again, the D-Bus thread ends
//! (`dbus::DbusThread::close`), and the connection goes, after a bounded wait for the compositor
//! where it has a secret's clip to drop. The Vulkan surface holds the
//! `wl_display` and `wl_surface` pointers, so neither goes before the render thread has dropped
//! the backend. The event queue holds no C object and drops when the loop ends, before them.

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
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::{
    self, ZxdgDecorationManagerV1,
};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::{
    self, Mode, ZxdgToplevelDecorationV1,
};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

use crate::accessibility::unix::{self as atspi, UnixAdapter};
use crate::accessibility::{LinuxAccessibility, LinuxSync};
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
use framebind_host::host::AccessibilitySync;

/// No Wayland connection, or one without the window's globals.
const NO_DISPLAY_LINE: &str = "start_error=NoDisplay";
/// The kernel refused the loop's `eventfd` or `timerfd`.
const NO_DESCRIPTORS_LINE: &str = "start_error=EventLoop";
/// The connection failed while the window was open.
const CONNECTION_LOST_LINE: &str = "display_error=ConnectionLost";
/// The compositor keeps a copy of each clip, so the copy of a revealed secret is refused.
const NO_SECRET_COPIES_LINE: &str = "limit=secret_copies";
/// How long the close waits, in milliseconds, for a compositor that keeps clips to read that it
/// has to drop one: it drops what it has not read when the connection ends. It answers in its next
/// turn; the bound is for one that hangs.
const LAST_REQUEST_WAIT_MS: u32 = 250;

/// The window's Wayland objects, which the driver's surface slot owns from the first configure
/// on: dropping it destroys them, after the render thread has stopped.
pub(super) struct WaylandWindow {
    surface: WlSurface,
    xdg_surface: XdgSurface,
    toplevel: XdgToplevel,
    decoration: Option<ZxdgToplevelDecorationV1>,
    /// The surface's viewport and fractional scale, where the compositor offers them.
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
}

impl SurfaceWindow for WaylandWindow {
    fn same_window(&self, other: &Self) -> bool {
        self.surface.id() == other.surface.id()
    }
}

impl Drop for WaylandWindow {
    /// The objects go in the order the protocols ask: the viewport, the fractional scale, the
    /// decoration and the toplevel before the surfaces, the `xdg_surface` before its
    /// `wl_surface`.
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

/// What the event queue's handlers run on.
pub(super) struct State {
    /// First, so it drops before the rest.
    pub(super) window: OnlyWindow<WindowState>,
    pub(super) process: ProcessState,
}

/// What belongs to one window.
pub(super) struct WindowState {
    /// First, so it drops before the rest.
    pub(super) driver: Driver<WaylandWindow, LinuxInput, LinuxSync>,
    /// The screen reader's adapter while one is on (`crate::accessibility`): ended before the
    /// window's objects and the bus's connection (`run`), and dropped right after the driver on
    /// an unwind.
    pub(super) accessibility: LinuxAccessibility<UnixAdapter>,
    /// The window until the first configure hands it to the driver.
    window: Option<WaylandWindow>,
    pub(super) frames: FrameSource<WaylandFrames>,
    /// The ticks the frame source's callbacks brought.
    ticks: Arc<Ticks>,
    timer: DeadlineTimer,
    /// The last `xdg_toplevel.configure`, in logical units, applied at its
    /// `xdg_surface.configure`.
    pub(super) pending: Configure,
    /// The window's scale, and its size in logical units (`scale_client`).
    pub(super) scale: WindowScale,
    /// The window's own frame where the compositor draws none (`decoration_client`).
    pub(super) decorations: Decorations,
    /// What keeps the app in the background.
    background: Background,
    /// The window's close was asked for; the loop carries it out at its next turn.
    pub(super) close_asked: bool,
    /// The window's `xdg_toplevel`, for the frame's requests: the driver's surface slot owns
    /// the window's objects from the first configure on. Gone with them at the close.
    pub(super) toplevel: XdgToplevel,
    /// The frame's buttons: the desktop's `button-layout` from the settings portal, GNOME's
    /// default (close only) until one comes.
    pub(super) buttons: ButtonLayout,
}

/// What the process has one of, whatever its windows. The connection, its globals and the wake
/// latch are [`run()`]'s own.
pub(super) struct ProcessState {
    descriptors: Descriptors,
    /// The seat the input comes from.
    pub(super) seat: SeatClient,
    /// The clipboard's objects, over the seat's data device.
    pub(super) clipboard: ClipboardClient,
    /// The outputs, for the scale of the surface on them.
    pub(super) outputs: OutputsClient,
    /// The `wl_display*` of the connection, which outlives this state.
    display: NonNull<c_void>,
    /// The check run, with `--check`.
    check: Option<CheckRun>,
}

impl WindowState {
    /// Carries out the driver's answer: a tick asked for goes to the frame source, and the timer
    /// of `process` follows the answer. The held key's timer, the cursor, the text input and the
    /// clipboard follow the driver after every call into it.
    pub(super) fn apply(&mut self, process: &ProcessState, next: NextWake) {
        if next == NextWake::Vsync {
            self.frames.ask(&self.driver.core);
        }
        let setting = self.timer.follow(next);
        if setting != TimerSetting::Keep && process.descriptors.set_timer(setting).is_err() {
            (self.driver.errors())(NO_DESCRIPTORS_LINE);
            self.driver.finish(NO_DISPLAY_EXIT_CODE);
        }
        if let Some(setting) = self.driver.repeat_timer()
            && process.descriptors.set_repeat_timer(setting).is_err()
        {
            (self.driver.errors())(NO_DESCRIPTORS_LINE);
            self.driver.finish(NO_DISPLAY_EXIT_CODE);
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
        let work = self.driver.accessibility.take_work();
        self.accessibility.carry_out(work);
    }

    /// The bus says that a screen reader is `on` or not: the adapter is made once
    /// (`LinuxAccessibility::screen_reader`).
    fn screen_reader(&mut self, on: bool) {
        self.accessibility.screen_reader(on);
    }

    /// What the adapter's thread told: its activation hands over the first tree, and the actions
    /// it queued all run, then one sync hands their tree over at once (`now_ns` `None`: the
    /// screen reader waits on it) and one answer is carried out.
    fn accessibility_signals(&mut self, process: &ProcessState) {
        let driver = &mut self.driver;
        let requests = self
            .accessibility
            .take_signals(&mut driver.accessibility, &mut driver.core.app);
        if !requests.is_empty() {
            let mut wanted = false;
            for request in requests {
                wanted |= driver.core.app.accessibility_action(request);
            }
            let density = driver.core.density();
            driver
                .accessibility
                .sync(&mut driver.core.app, density, None);
            let next = driver.input(wanted, now_ns());
            self.apply(process, next);
        }
        let work = self.driver.accessibility.take_work();
        self.accessibility.carry_out(work);
    }

    /// `event` happened to the window or the session: the app goes to the background or comes back
    /// when it decides so (`crate::background`).
    pub(super) fn placed(&mut self, event: PlaceEvent, process: &ProcessState) {
        if let PlaceEvent::Focused(focused) = event {
            self.accessibility.focus(focused);
        }
        // Before the first configure the window has no frame, and a compositor shows no window
        // without one: an app hidden now would never be shown.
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

    /// A tick came. While the app is in the background the first few draw its masked frame.
    fn masked_tick(&mut self) {
        if self.background.take_masked_tick() {
            self.driver.show_masked_frame();
            self.ask_masked_tick();
        }
    }

    /// Asks for the next tick that draws the masked frame, while there is one to come.
    fn ask_masked_tick(&self) {
        if self.background.wants_masked_tick() {
            self.frames.ask(&self.driver.core);
        }
    }

    /// The configure `configure_px`, in physical pixels at the window's scale, handed to the
    /// driver.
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
                // SAFETY: `display` is the connection's (`ProcessState::display`), which `run`
                // drops only after its `State` (`conn` is declared before it, so it also drops
                // after it on an unwind), and `window` holds the `wl_surface`. The driver's
                // surface slot keeps `window` until the render thread has dropped the backend:
                // `Driver::close` and `Driver`'s `Drop` release the slot
                // (`SurfaceSlot::release`: `detach`, then the window), and the driver
                // (`WindowState::driver`) is the first thing the state drops: `State::window`
                // is its first field, and holds only a number beside the `WindowState`, whose
                // first field the driver is. So both outlive it.
                let backend = unsafe { vulkan_backend(display, window, size, config, &errors) }?;
                Ok(frames.backend(backend, size))
            },
        );
        match made {
            Ok(next) => {
                // The scale may have changed the inset's pixels.
                if self.frame_to_app() {
                    self.frames.ask(&self.driver.core);
                }
                self.apply(process, next);
            }
            Err(error) => {
                // A fixed word, never the error's code (`error_kind`).
                (self.driver.errors())(&format!("render_error={}", error_kind(&error)));
                self.driver.finish(NO_DEVICE_EXIT_CODE);
            }
        }
    }
}

impl State {
    /// The window's close: the app masked and wiped, unless it is in the background already, a
    /// sensitive clip cleared, then the driver's close with [`CLOSED_EXIT_CODE`] (module docs).
    fn close_window(&mut self) {
        let window = self.window.get_mut();
        window.frames.set_background(true);
        window.driver.set_background(true, now_ns());
        self.clipboard_exit();
        self.window.get_mut().driver.finish(CLOSED_EXIT_CODE);
    }

    /// The check's timer fired: its lines go to the error log (standard error), and its end
    /// closes the window.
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
                    errors(NO_DESCRIPTORS_LINE);
                    driver.finish(NO_DISPLAY_EXIT_CODE);
                }
            }
            CheckStep::Finish => driver.finish(CLOSED_EXIT_CODE),
        }
    }
}

impl Guarded for State {
    fn errors(&self) -> Log {
        self.window.get().driver.errors()
    }

    fn close_after_panic(&mut self) {
        // The clipboard first, for the window's focus; it runs no app code, and a panic there must
        // not keep the window open.
        let errors = self.errors();
        guard_callback(&*errors, "clipboard_exit", (), || self.clipboard_exit());
        self.window.get_mut().driver.close_after_panic();
    }
}

/// A Vulkan backend drawing into `window`'s surface on `display`, at `size`; its version and kind
/// of device go to `log` ([`vulkan_log_line`]).
///
/// # Safety
/// `display` is the live `wl_display*` of the connection `window`'s objects belong to, and it
/// and `window`'s `wl_surface` stay alive until the returned backend is dropped.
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
    // A destroyed proxy reads as null: no window to draw into.
    let surface = NonNull::new(window.surface.id().as_ptr().cast::<c_void>())
        .ok_or(RenderError::SurfaceLost)?;
    // SAFETY: the caller's duty is `WaylandSurface::new`'s: the display and the surface stay
    // alive until every backend made with this surface is dropped.
    let surface = unsafe { WaylandSurface::new(display, surface) };
    // SAFETY: as above: the window of `surface` outlives the backend (the caller's duty).
    let backend = unsafe { VulkanBackend::new(&surface, size, config) }?;
    log(&vulkan_log_line(
        backend.vulkan_version(),
        backend.is_cpu_device(),
    ));
    Ok(Box::new(backend))
}

/// Opens the window for `config`'s app on the Wayland display and runs it until it closes.
/// Returns the exit code: [`CLOSED_EXIT_CODE`] after the window's close, and a fixed code after
/// one fixed line on `errors` for each failure.
pub(crate) fn run(config: AppConfig, errors: &Log) -> i32 {
    let check = check_requested(std::env::args_os()).then(CheckRun::new);
    let Ok(descriptors) = Descriptors::new(check.is_some()) else {
        errors(NO_DESCRIPTORS_LINE);
        return NO_DISPLAY_EXIT_CODE;
    };
    // The wake hook, and the D-Bus thread on it, first: the settings are read while the fonts
    // load, so the first frame has them.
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
        background: Background::new(config.masks_on_focus_loss()),
        accessibility: LinuxAccessibility::new(
            Box::new(atspi::make),
            Arc::clone(&wake),
            errors.clone(),
        ),
    };
    let Some(mut core) = start_core(fonts, errors, config) else {
        return START_REFUSED_EXIT_CODE;
    };
    if !keeping.takes_secrets() {
        errors(NO_SECRET_COPIES_LINE);
        // Before the first frame, so a field offers no copy that is refused.
        core.app_mut().set_secret_copies(false);
    }
    let mut input = LinuxInput::default();
    input.clipboard.set_keeping(keeping);
    let driver = crate::accessibility::driver(core, fling, FIELD_KEYS, input, errors.clone());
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
    // The one wait for another thread at start, bounded: the first configure draws next.
    settings.wait_first_read(FIRST_SETTINGS_WAIT);
    state.window.get_mut().settings_arrived(&settings);
    let code = run_loop(&conn, queue, &mut state, &latch, &settings, &signals);
    // The screen reader's adapter first, while the window and the bus's connection are there.
    state.window.get_mut().accessibility.end();
    // The close path after the driver's own close, which ended the loop: a signal ends the process
    // from here on; the D-Bus thread; the clipboard's and the driver's close again, which do what a
    // failure cut short and else nothing; the requests sent, then the state and the connection. The
    // event queue went when `run_loop` returned: it holds no C object, and the objects keep what
    // they need of it.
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

/// The connection from the environment, its globals and the window's event queue, or `None`
/// when no Wayland display answers (no `WAYLAND_DISPLAY`, no `libwayland-client`, a failed
/// first roundtrip).
fn connect() -> Option<(Connection, GlobalList, EventQueue<State>)> {
    let conn = Connection::connect_to_env().ok()?;
    let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
    Some((conn, globals, queue))
}

/// What the compositor behind `globals` does with a clip whose source is gone, for an app that
/// `accepts` a copy kept by the desktop or not.
fn clip_keeping(globals: &GlobalList, accepts: bool) -> ClipKeeping {
    let keeps = globals.contents().with_list(|globals| {
        let interfaces = globals.iter().map(|global| global.interface.as_str());
        keeps_clips(interfaces)
    });
    ClipKeeping::of(keeps, accepts)
}

/// What the app's config says of its window.
struct WindowChoices {
    identity: Option<WindowIdentity>,
    /// The app's place, with its rule for a lost focus.
    background: Background,
    /// The screen reader's adapter, none yet.
    accessibility: LinuxAccessibility<UnixAdapter>,
}

/// The window's objects and the state the handlers run on, the toplevel named by the app's
/// identity in `choices` or the program's file name ([`window_names`]), or `None` when the
/// compositor lacks `wl_compositor` or `xdg_wm_base`.
fn open_window(
    conn: &Connection,
    globals: &GlobalList,
    queue: &EventQueue<State>,
    driver: Driver<WaylandWindow, LinuxInput, LinuxSync>,
    descriptors: Descriptors,
    choices: WindowChoices,
) -> Option<State> {
    let qh = queue.handle();
    let display = NonNull::new(conn.backend().display_ptr().cast::<c_void>())?;
    let compositor: WlCompositor = globals.bind(&qh, 1..=6, ()).ok()?;
    // Version 7 adds the `constrained_*` states, which the window's own frame reads.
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
    let frame_toplevel = toplevel.clone();
    let decoration = decorations.map(|manager| {
        let decoration = manager.get_toplevel_decoration(&toplevel, &qh, id);
        decoration.set_mode(Mode::ServerSide);
        decoration
    });
    // The first commit, with no buffer, asks for the first configure. No render thread runs yet.
    surface.commit();
    let window = WindowState {
        driver,
        accessibility: choices.accessibility,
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
        scale: WindowScale::new(viewporter.is_some()),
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

/// The `poll` loop until the driver has an exit code: the tick that came, the close when the user,
/// the compositor or one of `signals` asked for it, flush, prepare the read, wait on the display, the wake and the timers, read and dispatch, then the wake's
/// delivery (a paste's read, the D-Bus thread's settings, then the plugins'), the deadline, the
/// held key and the clipboard's clear. A failed connection ends it with [`NO_DISPLAY_EXIT_CODE`].
///
/// A dispatch sets the tick's flag, and every path from a dispatch leads back to the top before
/// the next wait, so no tick waits for another event.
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
        // Both flags are read: a signal beside the window's button asks for the same close.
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
            // Events already queued: dispatch them before waiting.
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
                    if let Some(on) = settings.take_screen_reader() {
                        window.screen_reader(on);
                    }
                    window.accessibility_signals(&state.process);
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

/// Runs the handlers of every event queued, then tells the app where the pointer hovers. False
/// when the connection failed.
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

/// What a flush or a read of the connection did.
fn socket_step(result: Result<(), WaylandError>) -> SocketStep {
    SocketStep::of(result.map_err(|error| match error {
        WaylandError::Io(error) => Some(error.kind()),
        WaylandError::Protocol(_) => None,
    }))
}

/// Ends the loop after the connection failed. Inside the guard, since the end of an open press
/// runs the app's handlers.
fn lost(state: &mut State) -> i32 {
    guard_dispatch(state, |state| {
        let driver = &mut state.window.get_mut().driver;
        (driver.errors())(CONNECTION_LOST_LINE);
        driver.finish(NO_DISPLAY_EXIT_CODE);
    });
    let code = state.window.get().driver.exit_code();
    code.unwrap_or(NO_DISPLAY_EXIT_CODE)
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    /// A seat or an output that comes or goes after the start; the other globals are not used.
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

impl Dispatch<WlCompositor, ()> for State {
    /// `wl_compositor` has no events.
    fn event(
        state: &mut Self,
        _: &WlCompositor,
        _: <WlCompositor as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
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
    /// The end of a configure sequence: acknowledged, then the toplevel's size and state applied.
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
    /// The size and state to apply at the next `xdg_surface.configure`, and the close request.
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

impl Dispatch<ZxdgDecorationManagerV1, ()> for State {
    /// `zxdg_decoration_manager_v1` has no events.
    fn event(
        state: &mut Self,
        _: &ZxdgDecorationManagerV1,
        _: zxdg_decoration_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, WindowId> for State {
    /// The mode the compositor chose, applied at the next `xdg_surface.configure`: without
    /// server-side decorations the app draws the window's frame.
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
