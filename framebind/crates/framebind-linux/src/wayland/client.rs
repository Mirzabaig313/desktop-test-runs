//! The Wayland client: the connection through `libwayland-client` (loaded at run time), the
//! window (`wl_compositor`, `xdg_wm_base`, an `xdg_toplevel`, and server-side decorations where
//! `zxdg_decoration_manager_v1` is offered), and the event loop that runs them with the driver.
//!
//! Every `Dispatch::event` body runs inside [`guard_dispatch`] (desktop spec §14.9): a panic in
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
//! The close path, in this order: the driver closes the plugin queue, stops the render thread
//! and drops the window's objects; then the connection goes. The Vulkan surface holds the
//! `wl_display` and `wl_surface` pointers, so neither goes before the render thread has dropped
//! the backend. The event queue holds no C object and drops when the loop ends, before them.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;

use framebind_host::AppConfig;
use framebind_host::app_config::{CLOSED_EXIT_CODE, START_REFUSED_EXIT_CODE};
use framebind_host::host::init::init_guarded;
use framebind_host::host::{HostCore, Log};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;
use framebind_render::backend::{RenderBackend, RenderError};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;
use framebind_render::vulkan::VulkanBackend;
use framebind_text::FontCollection;
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::{
    self, ZxdgDecorationManagerV1,
};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::{
    self, Mode, ZxdgToplevelDecorationV1,
};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

use crate::check::{
    CHECK_POLL_MS, CheckCounts, CheckRun, CheckStep, check_requested, read_cpu_ticks,
};
use crate::driver::{Driver, Guarded, guard_dispatch};
use crate::event_loop::{Descriptors, SocketStep, TimerSetting, now_ns};
use crate::run::{NO_DEVICE_EXIT_CODE, NO_DISPLAY_EXIT_CODE};
use crate::wake::WakeLatch;
use crate::wayland::frames::{FrameSource, Ticks, WaylandFrames};
use crate::wayland::surface::WaylandSurface;
use crate::wayland::window::{Configure, app_name, is_suspended};

/// No font source: the host has no fonts to build the app with.
const NO_FONTS_LINE: &str = "start_error=NoFonts";
/// No Wayland connection, or one without the window's globals.
const NO_DISPLAY_LINE: &str = "start_error=NoDisplay";
/// The kernel refused the loop's `eventfd` or `timerfd`.
const NO_DESCRIPTORS_LINE: &str = "start_error=EventLoop";
/// The connection failed while the window was open.
const CONNECTION_LOST_LINE: &str = "display_error=ConnectionLost";

/// The window's Wayland objects, which the driver's surface slot owns from the first configure
/// on: dropping it destroys them, after the render thread has stopped.
struct WaylandWindow {
    surface: WlSurface,
    xdg_surface: XdgSurface,
    toplevel: XdgToplevel,
    decoration: Option<ZxdgToplevelDecorationV1>,
}

impl SurfaceWindow for WaylandWindow {
    fn same_window(&self, other: &Self) -> bool {
        self.surface.id() == other.surface.id()
    }
}

impl Drop for WaylandWindow {
    /// The objects go in the order the protocols ask: the decoration and the toplevel before
    /// their `xdg_surface`, and that before its `wl_surface`.
    fn drop(&mut self) {
        if let Some(decoration) = self.decoration.take() {
            decoration.destroy();
        }
        self.toplevel.destroy();
        self.xdg_surface.destroy();
        self.surface.destroy();
    }
}

/// What the event queue's handlers run on.
struct State {
    /// First, so it drops before the rest.
    driver: Driver<WaylandWindow>,
    /// The window until the first configure hands it to the driver.
    window: Option<WaylandWindow>,
    frames: FrameSource<WaylandFrames>,
    /// The ticks the frame source's callbacks brought.
    ticks: Arc<Ticks>,
    descriptors: Descriptors,
    /// The `wl_display*` of the connection, which outlives this state.
    display: NonNull<c_void>,
    /// The last `xdg_toplevel.configure`, applied at its `xdg_surface.configure`.
    pending: Configure,
    /// The check run, with `--check`.
    check: Option<CheckRun>,
}

impl State {
    /// Carries out the driver's answer: a tick asked for goes to the frame source, and the timer
    /// follows the answer.
    fn apply(&mut self, next: NextWake) {
        if next == NextWake::Vsync {
            self.frames.ask(&self.driver.core);
        }
        if self.descriptors.set_timer(TimerSetting::of(next)).is_err() {
            (self.driver.errors())(NO_DESCRIPTORS_LINE);
            self.driver.finish(NO_DISPLAY_EXIT_CODE);
        }
    }

    /// The check's timer fired: its lines go to the error log (standard error), and its end
    /// closes the window.
    fn check_fired(&mut self) {
        let counts = CheckCounts {
            presented: self.driver.core.presented_frames(),
            submitted: self.driver.core.submitted_frames(),
            empty_ticks: self.driver.empty_ticks(),
            at_rest: self.driver.is_at_rest(),
        };
        let Some(check) = self.check.as_mut() else {
            return;
        };
        let errors = self.driver.errors();
        match check.timer_fired(counts, read_cpu_ticks, &*errors) {
            CheckStep::Again { delay_ms } => {
                if self.descriptors.set_check_timer(delay_ms).is_err() {
                    errors(NO_DESCRIPTORS_LINE);
                    self.driver.finish(NO_DISPLAY_EXIT_CODE);
                }
            }
            CheckStep::Finish => self.driver.finish(CLOSED_EXIT_CODE),
        }
    }

    /// The configure the compositor asked for, handed to the driver.
    #[expect(
        unsafe_code,
        reason = "the backend's call: the window outlives the backend (SAFETY below)"
    )]
    fn configure(&mut self) {
        let display = self.display;
        let frames = &self.frames;
        let made: Result<NextWake, RenderError> = self.driver.configure(
            self.pending,
            now_ns(),
            &mut self.window,
            |window, size, config| {
                // SAFETY: `display` is the connection's, which `run` drops only after this
                // state (`conn` is declared before it, so it also drops after it on an unwind),
                // and `window` holds the `wl_surface`. The driver's surface slot keeps `window`
                // until the render thread has dropped the backend: `Driver::close` and
                // `Driver`'s `Drop` release the slot (`SurfaceSlot::release`: `detach`, then
                // the window), and the driver is the state's first field. So both outlive it.
                let backend = unsafe { vulkan_backend(display, window, size, config) }?;
                Ok(frames.backend(backend))
            },
        );
        match made {
            Ok(next) => self.apply(next),
            Err(error) => {
                (self.driver.errors())(&format!("render_error={error:?}"));
                self.driver.finish(NO_DEVICE_EXIT_CODE);
            }
        }
    }
}

impl Guarded for State {
    fn errors(&self) -> Log {
        self.driver.errors()
    }

    fn close_after_panic(&mut self) {
        self.driver.close_after_panic();
    }
}

/// A Vulkan backend drawing into `window`'s surface on `display`, at `size`.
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
) -> Result<Box<dyn RenderBackend>, RenderError> {
    // A destroyed proxy reads as null: no window to draw into.
    let surface = NonNull::new(window.surface.id().as_ptr().cast::<c_void>())
        .ok_or(RenderError::SurfaceLost)?;
    // SAFETY: the caller's duty is `WaylandSurface::new`'s: the display and the surface stay
    // alive until every backend made with this surface is dropped.
    let surface = unsafe { WaylandSurface::new(display, surface) };
    // SAFETY: as above: the window of `surface` outlives the backend (the caller's duty).
    let backend = unsafe { VulkanBackend::new(&surface, size, config) }?;
    Ok(Box::new(backend))
}

/// The host's fonts. It reads no system font: without a font source the host cannot build the
/// app, and the start ends with `start_error=NoFonts`.
fn system_fonts() -> Option<FontCollection> {
    None
}

/// Opens the window for `config`'s app on the Wayland display and runs it until it closes.
/// Returns the exit code: [`CLOSED_EXIT_CODE`] after the window's close, and a fixed code after
/// one fixed line on `errors` for each failure.
pub(crate) fn run(config: AppConfig, errors: &Log) -> i32 {
    let Some(fonts) = system_fonts() else {
        drop(config);
        errors(NO_FONTS_LINE);
        return START_REFUSED_EXIT_CODE;
    };
    let check = check_requested(std::env::args_os()).then(CheckRun::new);
    let Ok(descriptors) = Descriptors::new(check.is_some()) else {
        errors(NO_DESCRIPTORS_LINE);
        return NO_DISPLAY_EXIT_CODE;
    };
    let Some((conn, globals, queue)) = connect() else {
        errors(NO_DISPLAY_LINE);
        return NO_DISPLAY_EXIT_CODE;
    };
    let Some(core) = init_guarded(errors, || HostCore::new(fonts, errors.clone(), config)) else {
        return START_REFUSED_EXIT_CODE;
    };
    let Some(mut state) = open_window(&conn, &globals, &queue, core, descriptors, errors) else {
        errors(NO_DISPLAY_LINE);
        return NO_DISPLAY_EXIT_CODE;
    };
    if check.is_some() && state.descriptors.set_check_timer(CHECK_POLL_MS).is_err() {
        errors(NO_DESCRIPTORS_LINE);
        return NO_DISPLAY_EXIT_CODE;
    }
    state.check = check;
    let latch = Arc::new(WakeLatch::new(state.descriptors.wake_signal()));
    let hook = Arc::clone(&latch);
    state.driver.set_wake(Arc::new(move || hook.wake()));
    let code = run_loop(&conn, queue, &mut state, &latch);
    // The close path: the driver's close (plugin queue, render thread, window objects), the
    // destroy requests sent, then the state and the connection. The event queue went when
    // `run_loop` returned: it holds no C object, and the objects keep what they need of it.
    state.driver.close();
    let _ = conn.flush();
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

/// The window's objects and the state the handlers run on, or `None` when the compositor lacks
/// `wl_compositor` or `xdg_wm_base`.
fn open_window(
    conn: &Connection,
    globals: &GlobalList,
    queue: &EventQueue<State>,
    core: HostCore,
    descriptors: Descriptors,
    errors: &Log,
) -> Option<State> {
    let qh = queue.handle();
    let display = NonNull::new(conn.backend().display_ptr().cast::<c_void>())?;
    let compositor: WlCompositor = globals.bind(&qh, 1..=6, ()).ok()?;
    let wm_base: XdgWmBase = globals.bind(&qh, 1..=6, ()).ok()?;
    let decorations: Option<ZxdgDecorationManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    let surface = compositor.create_surface(&qh, ());
    let ticks = Arc::new(Ticks::default());
    let frames = WaylandFrames::new(
        conn.clone(),
        surface.clone(),
        Arc::clone(&ticks),
        descriptors.wake_signal(),
    );
    let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg_surface.get_toplevel(&qh, ());
    let name = app_name(std::env::current_exe().ok().as_deref());
    toplevel.set_title(name.clone());
    toplevel.set_app_id(name);
    let decoration = decorations.map(|manager| {
        let decoration = manager.get_toplevel_decoration(&toplevel, &qh, ());
        decoration.set_mode(Mode::ServerSide);
        decoration
    });
    // The first commit, with no buffer, asks for the first configure. No render thread runs yet.
    surface.commit();
    Some(State {
        driver: Driver::new(core, errors.clone()),
        frames: FrameSource::new(frames),
        ticks,
        window: Some(WaylandWindow {
            surface,
            xdg_surface,
            toplevel,
            decoration,
        }),
        descriptors,
        display,
        pending: Configure::default(),
        check: None,
    })
}

/// The `poll` loop until the driver has an exit code: the tick that came, flush, prepare the
/// read, wait on the display, the wake and the timer, read and dispatch, then the wake's
/// delivery and the deadline. A failed connection ends it with [`NO_DISPLAY_EXIT_CODE`].
///
/// A dispatch sets the tick's flag, and every path from a dispatch leads back to the top before
/// the next wait, so no tick waits for another event.
fn run_loop<S: Fn()>(
    conn: &Connection,
    mut queue: EventQueue<State>,
    state: &mut State,
    latch: &WakeLatch<S>,
) -> i32 {
    loop {
        if state.ticks.take() {
            guard_dispatch(state, |state| {
                let next = state.driver.tick(now_ns());
                state.apply(next);
            });
        }
        if let Some(code) = state.driver.exit_code() {
            return code;
        }
        let flushed = socket_step(conn.flush());
        if flushed == SocketStep::Failed {
            return lost(state);
        }
        let unsent = flushed == SocketStep::WouldBlock;
        let Some(guard) = queue.prepare_read() else {
            // Events already queued: dispatch them before waiting.
            if queue.dispatch_pending(state).is_err() {
                return lost(state);
            }
            continue;
        };
        let Ok(ready) = state.descriptors.wait(guard.connection_fd(), unsent) else {
            return lost(state);
        };
        if ready.display {
            if socket_step(guard.read().map(drop)) == SocketStep::Failed {
                return lost(state);
            }
        } else {
            drop(guard);
        }
        if queue.dispatch_pending(state).is_err() {
            return lost(state);
        }
        if ready.wake {
            state.descriptors.drain_wake();
            if latch.take() {
                guard_dispatch(state, |state| {
                    let next = state.driver.wake(now_ns());
                    state.apply(next);
                });
            }
        }
        if ready.timer {
            state.descriptors.drain_timer();
            guard_dispatch(state, |state| {
                let next = state.driver.deadline_reached();
                state.apply(next);
            });
        }
        if ready.check {
            state.descriptors.drain_check();
            guard_dispatch(state, State::check_fired);
        }
    }
}

/// What a flush or a read of the connection did.
fn socket_step(result: Result<(), WaylandError>) -> SocketStep {
    SocketStep::of(result.map_err(|error| match error {
        WaylandError::Io(error) => Some(error.kind()),
        WaylandError::Protocol(_) => None,
    }))
}

/// Ends the loop after the connection failed.
fn lost(state: &mut State) -> i32 {
    (state.driver.errors())(CONNECTION_LOST_LINE);
    state.driver.finish(NO_DISPLAY_EXIT_CODE);
    state.driver.exit_code().unwrap_or(NO_DISPLAY_EXIT_CODE)
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    /// Globals that come and go after the start are not used.
    fn event(
        state: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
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

impl Dispatch<WlSurface, ()> for State {
    /// The outputs the surface enters and its preferred scale are not used.
    fn event(
        state: &mut Self,
        _: &WlSurface,
        _: wl_surface::Event,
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

impl Dispatch<XdgSurface, ()> for State {
    /// The end of a configure sequence: acknowledged, then the toplevel's size and state applied.
    fn event(
        state: &mut Self,
        xdg_surface: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| {
            if let xdg_surface::Event::Configure { serial } = event {
                xdg_surface.ack_configure(serial);
                state.configure();
            }
        });
    }
}

impl Dispatch<XdgToplevel, ()> for State {
    /// The size and state to apply at the next `xdg_surface.configure`, and the close request.
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |state| match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                state.pending = Configure {
                    width,
                    height,
                    suspended: is_suspended(&states),
                };
            }
            xdg_toplevel::Event::Close => state.driver.finish(CLOSED_EXIT_CODE),
            _ => {}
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

impl Dispatch<ZxdgToplevelDecorationV1, ()> for State {
    /// The mode the compositor chose is not used: without server-side decorations the window
    /// has none.
    fn event(
        state: &mut Self,
        _: &ZxdgToplevelDecorationV1,
        _: zxdg_toplevel_decoration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        guard_dispatch(state, |_| {});
    }
}
