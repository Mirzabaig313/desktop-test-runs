//! The driver with the fake backend: what a frame callback, a configure, a wake, a panic and
//! the close do to the app and its surface.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use framebind_core::plugin::{Channel, HalfCall, HalfReply, PlatformHalf};
use framebind_core::{BuildCx, Density, FlingCurve, Signal};
use framebind_host::AppConfig;
use framebind_host::host::{HostCore, Log};
use framebind_host::plugin_native::QueueNative;
use framebind_host::surface::SurfaceWindow;
use framebind_host::testing::{FakeBackend, Probe, heap, lines, recording_log};
use framebind_host::vsync_arm::NextWake;
use framebind_render::backend::{RenderBackend, RenderError};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;

use super::{Driver, guard_dispatch};
use crate::run::DISPATCH_PANIC_EXIT_CODE;
use crate::test_support::fonts;
use crate::wayland::window::{Configure, DEFAULT_HEIGHT_DP, DEFAULT_WIDTH_DP};

pub(super) const FRAME_NS: i64 = 16_666_667;
/// The most frames a test draws to bring the gallery to rest.
const MAX_SETTLE_FRAMES: u32 = 200;
/// A hang guard only.
const WAIT: Duration = Duration::from_secs(10);

/// The shell's window as the tests see it: when it drops, it writes one line to the log saying
/// whether the backend and the plugin queue were gone first.
pub(super) struct TestWindow {
    id: u32,
    backend_dropped: Arc<AtomicBool>,
    queue: Arc<QueueNative>,
    log: Log,
}

impl SurfaceWindow for TestWindow {
    fn same_window(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // A closed queue refuses the wake and `wait` returns `None`; an open one returns the
        // wake at once, so this never blocks.
        self.queue.wake();
        let queue_closed = self.queue.wait().is_none();
        let backend_dropped = self.backend_dropped.load(Ordering::SeqCst);
        (self.log)(&format!(
            "window_dropped backend_dropped={backend_dropped} queue_closed={queue_closed}"
        ));
    }
}

/// A shown window's configure of `width` by `height`.
fn sized(width: i32, height: i32) -> Configure {
    Configure {
        width,
        height,
        suspended: false,
    }
}

/// A configure that keeps the size and suspends the window, or shows it again.
pub(super) fn suspended(suspended: bool) -> Configure {
    Configure {
        suspended,
        ..sized(0, 0)
    }
}

/// A driver of `config`'s app, its log, and the window the shell hands it at the first
/// configure.
pub(super) struct Fixture {
    pub(super) driver: Driver<TestWindow>,
    lines: Arc<Mutex<Vec<String>>>,
    window: Option<TestWindow>,
    probe: Option<Probe>,
}

pub(super) fn fixture_of(config: AppConfig) -> Fixture {
    let (lines, log) = recording_log();
    let log: Log = Arc::new(log);
    let core = HostCore::new(fonts(), Arc::clone(&log), config);
    let (fake, probe) = FakeBackend::new();
    let window = TestWindow {
        id: 1,
        backend_dropped: Arc::clone(&probe.was_dropped),
        queue: core.plugin_native(),
        log: Arc::clone(&log),
    };
    let mut driver = Driver::new(core, FlingCurve::Host, log);
    let next = driver
        .configure(sized(0, 0), 0, &mut Some(window), move |_, _, _| {
            Ok::<_, RenderError>(Box::new(fake) as Box<dyn RenderBackend>)
        })
        .expect("the fake backend starts");
    let mut fixture = Fixture {
        driver,
        lines,
        window: None,
        probe: Some(probe),
    };
    fixture.settle(next, FRAME_NS);
    fixture
}

pub(super) fn gallery() -> Fixture {
    fixture_of(AppConfig::new(framebind_gallery::gallery))
}

impl Fixture {
    /// Answers each tick the driver asks for until it asks for none.
    pub(super) fn settle(&mut self, mut next: NextWake, mut now_ns: i64) {
        for _ in 0..MAX_SETTLE_FRAMES {
            if next != NextWake::Vsync {
                return;
            }
            next = self.driver.tick(now_ns);
            now_ns += FRAME_NS;
        }
        panic!("the app did not come to rest");
    }

    /// A configure of the attached window.
    pub(super) fn configure(&mut self, asked: Configure, now_ns: i64) -> NextWake {
        self.driver
            .configure(asked, now_ns, &mut None, never)
            .expect("no backend is made")
    }

    fn submitted(&self) -> u64 {
        self.driver.core.submitted_frames()
    }

    pub(super) fn lines(&self) -> Vec<String> {
        lines(&self.lines)
    }
}

/// A backend factory a configure of a known size never calls.
fn never(_: &TestWindow, _: Size, _: &RendererConfig) -> Result<Box<dyn RenderBackend>, ()> {
    unreachable!("an attached driver makes no second backend")
}

#[test]
fn the_first_configure_attaches_and_draws() {
    let fixture = gallery();
    assert!(fixture.submitted() >= 1, "the first frame needs no tick");
    let probe = fixture.probe.as_ref().expect("the probe is kept");
    let resizes = probe.resizes.lock().expect("resizes lock").clone();
    assert!(resizes.is_empty(), "made at its size: {resizes:?}");
    let size = Size {
        w: u32::try_from(DEFAULT_WIDTH_DP).expect("positive"),
        h: u32::try_from(DEFAULT_HEIGHT_DP).expect("positive"),
    };
    assert_eq!(fixture.driver.size(), Some(size));
}

#[test]
fn a_frame_callback_draws_only_when_armed() {
    let mut fixture = gallery();
    assert!(fixture.driver.is_at_rest());
    let before = fixture.submitted();
    // A change the app would draw, while nothing asked for a frame.
    fixture.driver.core.app.repaint_all();
    let next = fixture.driver.tick(FRAME_NS * 300);
    assert_eq!(fixture.submitted(), before, "an unarmed tick draws nothing");
    assert_eq!(next, NextWake::Unchanged);

    assert_eq!(fixture.driver.input(true, FRAME_NS * 301), NextWake::Vsync);
    assert!(!fixture.driver.is_at_rest());
    assert_eq!(
        fixture.driver.input(true, FRAME_NS * 301),
        NextWake::Unchanged,
        "one tick is owed"
    );
    fixture.driver.tick(FRAME_NS * 302);
    assert_eq!(fixture.submitted(), before + 1, "the armed tick draws");
}

#[test]
fn a_frame_callback_makes_no_heap_operation() {
    let mut fixture = gallery();
    let _serial = heap::exclusive();
    let unarmed = heap::ops_here(|| {
        fixture.driver.tick(FRAME_NS * 300);
    });
    assert_eq!(unarmed, 0, "a tick at rest");
    fixture.driver.input(true, FRAME_NS * 301);
    let armed = heap::ops_here(|| {
        fixture.driver.tick(FRAME_NS * 302);
    });
    assert_eq!(armed, 0, "an armed tick with nothing changed");
}

#[test]
fn a_same_size_configure_allocates_nothing() {
    let mut fixture = gallery();
    let _serial = heap::exclusive();
    let mut next = None;
    let ops = heap::ops_here(|| {
        guard_dispatch(&mut fixture.driver, |driver| {
            let same = sized(DEFAULT_WIDTH_DP, DEFAULT_HEIGHT_DP);
            next = Some(driver.configure(same, 0, &mut None, never));
        });
    });
    assert_eq!(ops, 0);
    // Read outside the guard, which would catch a failed assertion.
    assert_eq!(next, Some(Ok(NextWake::Unchanged)));
}

/// A draw outside a tick would present twice while the window is hidden, which blocks the render
/// thread in Mesa's FIFO present.
#[test]
fn the_next_tick_draws_a_new_size() {
    let mut fixture = gallery();
    let before = fixture.submitted();
    let next = fixture.configure(sized(800, 600), FRAME_NS * 300);
    assert_eq!(next, NextWake::Vsync);
    assert_eq!(fixture.driver.size(), Some(Size { w: 800, h: 600 }));
    assert_eq!(fixture.submitted(), before, "the configure draws nothing");
    let again = fixture.configure(sized(810, 600), FRAME_NS * 300);
    assert_eq!(again, NextWake::Unchanged, "one tick is owed");
    assert_eq!(fixture.submitted(), before);
    fixture.settle(next, FRAME_NS * 301);
    assert!(fixture.submitted() > before, "the tick draws");
}

#[test]
fn a_suspended_window_asks_for_no_tick() {
    let mut fixture = gallery();
    let at = FRAME_NS * 300;
    assert_eq!(
        fixture.configure(suspended(true), at),
        NextWake::Nothing,
        "the timer is cancelled"
    );
    assert_eq!(fixture.driver.input(true, at), NextWake::Unchanged);
    assert_eq!(fixture.driver.deadline_reached(), NextWake::Unchanged);
    let resized = Configure {
        suspended: true,
        ..sized(800, 600)
    };
    assert_eq!(fixture.configure(resized, at), NextWake::Unchanged);
    let before = fixture.submitted();
    let next = fixture.configure(suspended(false), at);
    assert_eq!(next, NextWake::Vsync, "shown again");
    fixture.settle(next, at + FRAME_NS);
    assert!(fixture.submitted() > before, "the size that came meanwhile");
    assert_eq!(fixture.driver.size(), Some(Size { w: 800, h: 600 }));
}

#[test]
fn a_tick_while_suspended_draws_nothing() {
    let mut fixture = gallery();
    let at = FRAME_NS * 300;
    assert_eq!(fixture.driver.input(true, at), NextWake::Vsync);
    fixture.driver.core.app.repaint_all();
    fixture.configure(suspended(true), at);
    let before = fixture.submitted();
    assert_eq!(fixture.driver.tick(at), NextWake::Unchanged);
    assert_eq!(fixture.submitted(), before);
    assert_eq!(
        fixture.configure(suspended(false), at),
        NextWake::Vsync,
        "the tick that came is no longer owed"
    );
    fixture.driver.tick(at + FRAME_NS);
    assert_eq!(fixture.submitted(), before + 1);
}

#[test]
fn a_tick_that_draws_nothing_is_counted() {
    let mut fixture = gallery();
    let empty = fixture.driver.empty_ticks();
    fixture.driver.input(true, FRAME_NS * 300);
    fixture.driver.tick(FRAME_NS * 301);
    assert_eq!(fixture.driver.empty_ticks(), empty + 1, "nothing changed");
    fixture.driver.core.app.repaint_all();
    fixture.driver.input(true, FRAME_NS * 302);
    fixture.driver.tick(FRAME_NS * 303);
    assert_eq!(fixture.driver.empty_ticks(), empty + 1, "one frame drawn");
}

#[test]
fn a_refused_configure_keeps_the_surface() {
    let mut fixture = gallery();
    let next = fixture.configure(sized(-5, 600), FRAME_NS * 300);
    assert_eq!(next, NextWake::Unchanged);
    assert_eq!(fixture.driver.size().map(|s| s.w), Some(1024));
}

#[test]
fn close_stops_rendering_before_the_surface_drops() {
    let mut fixture = gallery();
    fixture.driver.close();
    let probe = fixture.probe.take().expect("the probe is kept");
    assert_eq!(
        probe.dropped.try_recv().as_deref(),
        Ok("framebind-render"),
        "the render thread dropped the backend"
    );
    assert_eq!(
        fixture.lines(),
        ["window_dropped backend_dropped=true queue_closed=true"]
    );
    assert!(fixture.window.is_none());
}

#[test]
fn a_panic_in_dispatch_closes_the_window_once() {
    let mut fixture = gallery();
    guard_dispatch(&mut fixture.driver, |_| panic!("a handler panics"));
    assert!(fixture.driver.is_closed());
    assert_eq!(
        fixture.lines(),
        [
            "panic=dispatch",
            "window_dropped backend_dropped=true queue_closed=true"
        ]
    );
    guard_dispatch(&mut fixture.driver, |_| panic!("a later handler panics"));
    let mut answers = None;
    guard_dispatch(&mut fixture.driver, |driver| {
        answers = Some((driver.tick(FRAME_NS * 300), driver.wake(FRAME_NS * 300)));
    });
    assert_eq!(
        answers,
        Some((NextWake::Unchanged, NextWake::Unchanged)),
        "a closed window draws and delivers nothing"
    );
    assert_eq!(
        fixture.lines(),
        [
            "panic=dispatch",
            "window_dropped backend_dropped=true queue_closed=true",
            "panic=dispatch"
        ],
        "the second panic is logged and closes nothing more"
    );
}

/// A window whose drop panics, so the close of its driver does.
struct PanickingWindow;

impl SurfaceWindow for PanickingWindow {
    fn same_window(&self, _: &Self) -> bool {
        true
    }
}

impl Drop for PanickingWindow {
    fn drop(&mut self) {
        panic!("the window's drop panics");
    }
}

/// A driver of the gallery whose close panics.
fn panicking_close() -> Driver<PanickingWindow> {
    let (_, log) = recording_log();
    let log: Log = Arc::new(log);
    let config = AppConfig::new(framebind_gallery::gallery);
    let core = HostCore::new(fonts(), Arc::clone(&log), config);
    let mut driver = Driver::new(core, FlingCurve::Host, log);
    let (fake, _) = FakeBackend::new();
    driver
        .configure(sized(0, 0), 0, &mut Some(PanickingWindow), |_, _, _| {
            Ok::<_, RenderError>(Box::new(fake) as Box<dyn RenderBackend>)
        })
        .expect("the fake backend starts");
    driver
}

#[test]
fn a_panic_in_the_close_keeps_the_code() {
    let mut driver = panicking_close();
    guard_dispatch(&mut driver, |_| panic!("a handler panics"));
    assert_eq!(driver.exit_code(), Some(DISPATCH_PANIC_EXIT_CODE));

    let mut driver = panicking_close();
    guard_dispatch(&mut driver, |driver| driver.finish(0));
    assert_eq!(
        driver.exit_code(),
        Some(DISPATCH_PANIC_EXIT_CODE),
        "a close that panics is no clean exit"
    );
}

#[test]
fn the_first_exit_code_wins() {
    let mut fixture = gallery();
    assert_eq!(fixture.driver.exit_code(), None);
    fixture.driver.finish(4);
    fixture.driver.finish(0);
    assert_eq!(fixture.driver.exit_code(), Some(4));
}

#[test]
fn a_backend_that_fails_releases_the_window() {
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let core = HostCore::new(
        fonts(),
        Arc::clone(&log),
        AppConfig::new(framebind_gallery::gallery),
    );
    let window = TestWindow {
        id: 1,
        backend_dropped: Arc::new(AtomicBool::new(true)),
        queue: core.plugin_native(),
        log: Arc::clone(&log),
    };
    let mut driver = Driver::new(core, FlingCurve::Host, log);
    let made = driver.configure(sized(0, 0), 0, &mut Some(window), |_, _, _| {
        Err::<Box<dyn RenderBackend>, _>(RenderError::SurfaceLost)
    });
    assert!(matches!(made, Err(RenderError::SurfaceLost)), "{made:?}");
    assert_eq!(driver.size(), None, "no surface is attached");
    assert_eq!(
        lines(&recorded),
        ["window_dropped backend_dropped=true queue_closed=false"],
        "the window goes at once, and the app stays until the close"
    );
}

#[test]
fn a_wake_delivers_and_asks_for_a_tick() {
    let mut fixture = gallery();
    let delivered = Rc::new(Cell::new(0));
    let seen = Rc::clone(&delivered);
    let sender = fixture.driver.core.app.update(move || {
        framebind_core::ui_channel(move |()| {
            seen.set(seen.get() + 1);
        })
    });
    let hooks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&hooks);
    fixture.driver.set_wake(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    }));
    sender.send(()).expect("the app is alive");
    assert_eq!(hooks.load(Ordering::SeqCst), 1, "the send called the hook");
    assert_eq!(fixture.driver.wake(FRAME_NS * 300), NextWake::Vsync);
    assert_eq!(delivered.get(), 1);
    assert_eq!(
        fixture.driver.wake(FRAME_NS * 300),
        NextWake::Unchanged,
        "nothing more to deliver, and the source stays armed"
    );
}

/// The channel of [`KeepingHalf`].
const HALF: Channel = Channel::new("test.half");

/// A platform half that hands each call's reply to the test, which answers when it wants.
struct KeepingHalf {
    replies: Mutex<mpsc::Sender<HalfReply>>,
}

impl PlatformHalf for KeepingHalf {
    fn channel(&self) -> Channel {
        HALF
    }

    fn call(&self, call: HalfCall) {
        let replies = self.replies.lock().expect("replies lock");
        let _ = replies.send(call.into_reply());
    }
}

/// An app whose root called a platform half: its driver, the call's open reply, and how many
/// answers the app got.
fn waiting_for_a_half() -> (Fixture, HalfReply, Rc<Cell<u32>>) {
    let (replies, kept) = mpsc::channel();
    let answers = Rc::new(Cell::new(0));
    let seen = Rc::clone(&answers);
    let config = AppConfig::new(move || {
        HALF.call(0, Vec::new(), move |_| seen.set(seen.get() + 1));
        |cx: &mut BuildCx| cx.element()
    })
    .platform_half(KeepingHalf {
        replies: Mutex::new(replies),
    });
    let fixture = fixture_of(config);
    let reply = kept.recv_timeout(WAIT).expect("the half got the call");
    (fixture, reply, answers)
}

/// Sets a wake hook on `driver` that counts its calls.
fn count_wakes(driver: &mut Driver<TestWindow>) -> Arc<AtomicUsize> {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&wakes);
    driver.set_wake(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    }));
    wakes
}

#[test]
fn a_platform_halfs_reply_wakes_the_loop() {
    let (mut fixture, reply, answers) = waiting_for_a_half();
    let wakes = count_wakes(&mut fixture.driver);
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "nothing waits");
    reply.send(Ok(Vec::new()));
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the reply called the hook");
    assert_eq!(fixture.driver.wake(FRAME_NS * 300), NextWake::Vsync);
    assert_eq!(answers.get(), 1);
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "one wake, one delivery");
}

#[test]
fn a_reply_before_the_hook_is_not_lost() {
    let (mut fixture, reply, answers) = waiting_for_a_half();
    reply.send(Ok(Vec::new()));
    let wakes = count_wakes(&mut fixture.driver);
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "the owed wake comes");
    fixture.driver.wake(FRAME_NS * 300);
    assert_eq!(answers.get(), 1);
}

#[test]
fn the_desktop_host_sets_compact_density() {
    let seen: Rc<Cell<Option<Signal<Density>>>> = Rc::default();
    let kept = Rc::clone(&seen);
    let config = AppConfig::new(move || {
        let kept = Rc::clone(&kept);
        move |cx: &mut BuildCx| {
            kept.set(Some(cx.env().density));
            cx.element()
        }
    });
    let mut fixture = fixture_of(config);
    let density = seen.get().expect("the root was built");
    let read = fixture.driver.core.app.update(|| density.get_untracked());
    assert_eq!(read, Density::Compact);
}

#[test]
fn a_stale_deadline_asks_for_nothing() {
    let mut fixture = gallery();
    assert_eq!(
        fixture.driver.deadline_reached(),
        NextWake::Unchanged,
        "no timer was set at rest"
    );
}
