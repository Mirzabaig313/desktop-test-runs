use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use framebind_core::image::ImageError;
use framebind_core::plugin::{Channel, HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_core::{
    BuildCx, Density, FieldKeyRules, FlingCurve, Image, ImageState, Key, KeyEvent, Lifecycle,
    Modifiers, Signal, View, effect, on_window_close, signal,
};
use framebind_render::backend::{RenderBackend, RenderError};
use framebind_render::geometry::Size;
use framebind_text::EditBuffer;

use super::testing::{self, FIELD_KEYS, FRAME_NS, TestInput, TestWindow, never, sized, suspended};
use super::window_size::{DEFAULT_HEIGHT_DP, DEFAULT_WIDTH_DP};
use super::{Configure, DISPATCH_PANIC_EXIT_CODE, Driver, guard_dispatch, start_core};
use crate::AppConfig;
use crate::host::Log;
use crate::surface::SurfaceWindow;
use crate::test_support::{TinyDecoder, encoded, fonts};
use crate::testing::{FakeBackend, heap, lines, recording_log};
use crate::vsync_arm::NextWake;

/// Only guards against a hang.
const WAIT: Duration = Duration::from_secs(10);

type Fixture = testing::Fixture<TestInput>;

fn fixture_of(config: AppConfig) -> Fixture {
    testing::fixture_of(fonts(), config, TestInput)
}

fn gallery() -> Fixture {
    fixture_of(AppConfig::new(framebind_gallery::gallery))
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
    // Something to draw, although no frame was asked for.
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
    // Checked outside the guard, which would catch a failed assertion.
    assert_eq!(next, Some(Ok(NextWake::Unchanged)));
}

/// Presenting twice while the window is hidden would block the render thread in Mesa's FIFO
/// present.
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

fn panicking_close() -> Driver<PanickingWindow, TestInput> {
    let (_, log) = recording_log();
    let log: Log = Arc::new(log);
    let config = AppConfig::new(framebind_gallery::gallery);
    let core = start_core(fonts(), &log, config).expect("the app builds");
    let mut driver = Driver::new(core, FlingCurve::Host, FIELD_KEYS, TestInput, log);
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

/// The app saves in the background, then gets its last call while its plugins still answer.
#[test]
fn the_app_gets_its_last_call_before_the_plugins_close() {
    struct Recording(Arc<Mutex<Vec<&'static str>>>);
    impl PlatformHalf for Recording {
        fn channel(&self) -> Channel {
            Channel::plain("test.last_call")
        }
        fn call(&self, call: HalfCall) {
            call.reply(Ok(Vec::new()));
        }
        fn close(&self) {
            self.0.lock().expect("no test panicked").push("plugins");
        }
    }
    let order = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::clone(&order);
    let config = AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let foreground = cx.env().foreground;
            on_window_close(move |hold| {
                let call = if foreground.get_untracked() {
                    "app, still shown"
                } else {
                    "app"
                };
                std::thread::spawn(move || {
                    calls.lock().expect("no test panicked").push(call);
                    drop(hold);
                });
            });
            cx.element()
        }
    })
    .platform_half(Recording(Arc::clone(&order)));
    let mut fixture = fixture_of(config);
    fixture.driver.finish(0);
    fixture.driver.finish(0);
    assert_eq!(*order.lock().expect("no test panicked"), ["app", "plugins"]);
}

/// After a panic the app's state cannot be trusted, so nothing is saved from it.
#[test]
fn a_panic_gives_no_last_call() {
    let called = Rc::new(Cell::new(false));
    let seen = Rc::clone(&called);
    let mut fixture = fixture_of(AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            on_window_close(move |_| seen.set(true));
            cx.element()
        }
    }));
    guard_dispatch(&mut fixture.driver, |_| panic!("a handler panics"));
    assert!(fixture.driver.is_closed());
    assert!(!called.get());
}

#[test]
fn a_backend_that_fails_releases_the_window() {
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let config = AppConfig::new(framebind_gallery::gallery);
    let core = start_core(fonts(), &log, config).expect("the app builds");
    let window = TestWindow {
        id: 1,
        backend_dropped: Arc::new(AtomicBool::new(true)),
        queue: core.plugin_native(),
        log: Arc::clone(&log),
    };
    let mut driver: Driver<_, TestInput> =
        Driver::new(core, FlingCurve::Host, FIELD_KEYS, TestInput, log);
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

const HALF: Channel = Channel::plain("test.half");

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

fn count_wakes(driver: &mut Driver<TestWindow, TestInput>) -> Arc<AtomicUsize> {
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
fn a_call_with_no_half_answers_missing() {
    const OTHER: Channel = Channel::plain("test.other");
    let answer = Rc::new(RefCell::new(None));
    let seen = Rc::clone(&answer);
    let config = AppConfig::new(move || {
        let seen = Rc::clone(&seen);
        OTHER.call(0, Vec::new(), move |reply| {
            *seen.borrow_mut() = Some(reply.map(|payload| payload.len()));
        });
        |cx: &mut BuildCx| cx.element()
    });
    let mut fixture = fixture_of(config);
    fixture.driver.wake(FRAME_NS * 300);
    assert_eq!(*answer.borrow(), Some(Err(PluginError::Missing)));
}

struct PictureFile {
    folder: PathBuf,
    path: PathBuf,
}

impl PictureFile {
    fn new(folder: PathBuf, name: &str) -> PictureFile {
        std::fs::create_dir_all(&folder).expect("the folder is made");
        let path = folder.join(name);
        std::fs::write(&path, &*encoded()).expect("the picture is written");
        PictureFile { folder, path }
    }
}

impl Drop for PictureFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_dir(&self.folder);
    }
}

/// In memory, a file on the disk, and one of the program's own assets, beside this test binary.
fn a_picture_of_each_source() -> (Vec<Image>, [PictureFile; 2]) {
    let name = format!("framebind-ports-{}.tiny", std::process::id());
    let program = std::env::current_exe().expect("this program's path");
    let beside = program.parent().expect("its folder").join("assets");
    let own = PictureFile::new(beside, &name);
    let elsewhere = std::env::temp_dir().join(format!("framebind-ports-{}", std::process::id()));
    let file = PictureFile::new(elsewhere, &name);
    let path = file.path.to_str().expect("a UTF-8 path");
    let images = vec![
        Image::from_bytes(encoded()).expect("a picture"),
        Image::from_file(path).expect("an absolute path"),
        Image::from_asset(&name).expect("a plain name"),
    ];
    (images, [own, file])
}

#[test]
fn the_core_has_the_three_picture_ports() {
    let (images, _files) = a_picture_of_each_source();
    let (mut fixture, states) = testing::pictures(fonts(), images, TestInput, |config| {
        config.__with_image_decoder(Arc::new(TinyDecoder))
    });
    assert_eq!(states, [ImageState::Shown; 3]);
    let held = |fixture: &mut Fixture| {
        let app = fixture.driver.core.app_mut();
        app.image_stats().bytes_held
    };
    assert!(held(&mut fixture) > 0);
    fixture.driver.set_background(true, FRAME_NS * 100_000);
    assert_eq!(held(&mut fixture), 0, "the background drops the pictures");
}

#[test]
fn no_decoder_leaves_pictures_unavailable() {
    let images = vec![Image::from_bytes(encoded()).expect("a picture")];
    let (_, states) = testing::pictures(fonts(), images, TestInput, |config| config);
    assert_eq!(states, [ImageState::Failed(ImageError::Unavailable)]);
}

struct ClosingHalf {
    go: Mutex<mpsc::Receiver<()>>,
    closed: Arc<AtomicBool>,
}

impl PlatformHalf for ClosingHalf {
    fn channel(&self) -> Channel {
        HALF
    }

    fn call(&self, call: HalfCall) {
        drop(call);
    }

    fn close(&self) {
        let _ = self.go.lock().expect("go lock").recv_timeout(WAIT);
        self.closed.store(true, Ordering::SeqCst);
    }
}

fn with_closing_half() -> (Fixture, mpsc::Sender<()>, Arc<AtomicBool>) {
    let (go, wait) = mpsc::channel();
    let closed = Arc::new(AtomicBool::new(false));
    let config = AppConfig::new(|| |cx: &mut BuildCx| cx.element()).platform_half(ClosingHalf {
        go: Mutex::new(wait),
        closed: Arc::clone(&closed),
    });
    (fixture_of(config), go, closed)
}

const WINDOW_DROPPED: &str = "window_dropped backend_dropped=true queue_closed=true";

#[test]
fn a_slow_half_has_closed_before_the_window_goes() {
    let (mut fixture, go, closed) = with_closing_half();
    let halves = fixture.driver.core.halves.as_ref().expect("the router");
    // The half's `close` cannot return before the driver waits for it.
    halves.seam_in_close_wait(move || {
        let _ = go.send(());
    });
    fixture.driver.close();
    assert!(closed.load(Ordering::SeqCst));
    assert_eq!(
        fixture.lines(),
        ["plugin_halves=1", WINDOW_DROPPED],
        "within the bound"
    );
}

#[test]
fn a_half_that_never_closes_is_left_once() {
    let (mut fixture, go, closed) = with_closing_half();
    let halves = fixture.driver.core.halves.as_ref().expect("the router");
    let waits = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&waits);
    halves.seam_in_close_wait(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    fixture.driver.close();
    assert!(!closed.load(Ordering::SeqCst), "left in its `close`");
    fixture.driver.close();
    assert_eq!(
        waits.load(Ordering::SeqCst),
        1,
        "a second close waits for nothing"
    );
    assert_eq!(
        fixture.lines(),
        ["plugin_halves=1", "plugin_half_close=late", WINDOW_DROPPED]
    );
    drop(go);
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

fn scaled(width: i32, height: i32, scale: f32) -> Configure {
    Configure {
        scale,
        ..sized(width, height)
    }
}

#[test]
fn the_scale_reaches_the_app() {
    let mut fixture = gallery();
    assert_eq!(fixture.driver.core.density(), super::UNSCALED);
    let at = FRAME_NS * 300;
    let next = fixture.configure(scaled(2048, 1440, 2.0), at);
    assert_eq!(next, NextWake::Vsync);
    assert_eq!(fixture.driver.core.density(), 2.0);
    fixture.settle(next, at + FRAME_NS);
    assert_eq!(fixture.driver.size(), Some(Size { w: 2048, h: 1440 }));
}

#[test]
fn a_new_scale_at_the_same_size_redraws() {
    let mut fixture = gallery();
    let at = FRAME_NS * 300;
    let before = fixture.submitted();
    let next = fixture.configure(scaled(1024, 720, 1.25), at);
    assert_eq!(next, NextWake::Vsync, "the app lays out at the new scale");
    assert_eq!(fixture.driver.core.density(), 1.25);
    fixture.settle(next, at + FRAME_NS);
    assert!(fixture.submitted() > before);
    let again = fixture.configure(scaled(1024, 720, 1.25), at + FRAME_NS * 100);
    assert_eq!(again, NextWake::Unchanged, "the same scale again");
}

#[test]
fn a_refused_scale_keeps_the_window() {
    let mut fixture = gallery();
    for scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let next = fixture.configure(scaled(1024, 720, scale), FRAME_NS * 300);
        assert_eq!(next, NextWake::Unchanged, "scale {scale}");
        assert_eq!(fixture.driver.core.density(), super::UNSCALED);
    }
}

fn field_fixture(field_keys: FieldKeyRules) -> (Fixture, Signal<EditBuffer>) {
    let kept: Rc<Cell<Option<Signal<EditBuffer>>>> = Rc::default();
    let root = Rc::clone(&kept);
    let config = AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let buffer = signal(EditBuffer::new(""));
            root.set(Some(buffer));
            framebind_widgets::text_field(buffer).build(cx)
        }
    });
    let mut fixture = testing::fixture_with(fonts(), config, field_keys, TestInput);
    let buffer = kept.get().expect("the root was built");
    assert!(
        fixture
            .driver
            .core
            .key_event(KeyEvent::new(Key::Tab, Modifiers::default())),
        "Tab focuses the field"
    );
    (fixture, buffer)
}

/// The field's text after Alt+X.
fn after_alt_x(field_keys: FieldKeyRules) -> String {
    let (mut fixture, buffer) = field_fixture(field_keys);
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    fixture
        .driver
        .core
        .key_event(KeyEvent::new(Key::Char('x'), alt));
    fixture
        .driver
        .core
        .app_mut()
        .update(|| buffer.with(|b| b.text().to_owned()))
}

#[test]
fn the_shells_field_keys_reach_the_app() {
    assert_eq!(
        after_alt_x(FieldKeyRules::new()),
        "x",
        "typed without the rule"
    );
    let shortcuts = FieldKeyRules::new().with_alt_shortcuts(true);
    assert_eq!(after_alt_x(shortcuts), "", "a shortcut, no text");
}

#[test]
fn the_check_reads_the_drivers_counts() {
    let mut fixture = gallery();
    let before = fixture.driver.empty_ticks();
    fixture.driver.tick(FRAME_NS * 300);
    let counts = fixture.driver.check_counts();
    assert_eq!(counts.empty_ticks, before + 1);
    assert_eq!(counts.submitted, fixture.submitted());
    assert_eq!(counts.presented, fixture.driver.core.presented_frames());
    assert!(counts.at_rest);
}

fn lifecycle_app(seen: &Rc<RefCell<Vec<Lifecycle>>>) -> AppConfig {
    let seen = Rc::clone(seen);
    AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let lifecycle = cx.env().lifecycle;
            effect(move || seen.borrow_mut().push(lifecycle.get()));
            framebind_widgets::text("Account number 1234").build(cx)
        }
    })
}

/// The panic goes on only after the wipe, which the close would not repeat for a suspended window.
#[test]
fn a_panic_as_the_input_ends_does_not_stop_the_wipe() {
    let seen = Rc::default();
    let mut fixture = fixture_of(lifecycle_app(&seen));
    assert!(
        fixture
            .driver
            .core
            .app
            .text_painter_mut()
            .cached_paragraphs()
            > 0
    );
    testing::PANIC_AS_INPUT_ENDS.set(true);
    let moved = catch_unwind(AssertUnwindSafe(|| {
        fixture.driver.set_background(true, FRAME_NS * 300)
    }));
    assert!(moved.is_err(), "the shell's guard still sees it");
    assert_eq!(seen.borrow().last(), Some(&Lifecycle::Background));
    let painter = fixture.driver.core.app.text_painter_mut();
    assert_eq!(painter.cached_paragraphs(), 0, "wiped");
    assert!(fixture.driver.is_suspended());
}

#[test]
fn the_background_wipes_and_the_return_lays_out() {
    let seen = Rc::default();
    let mut fixture = fixture_of(lifecycle_app(&seen));
    let now = FRAME_NS * 300;
    let cached = |fixture: &mut Fixture| {
        fixture
            .driver
            .core
            .app
            .text_painter_mut()
            .cached_paragraphs()
    };
    assert!(cached(&mut fixture) > 0);
    seen.borrow_mut().clear();
    assert_eq!(fixture.driver.set_background(true, now), NextWake::Nothing);
    assert_eq!(*seen.borrow(), [Lifecycle::Background]);
    assert_eq!(cached(&mut fixture), 0, "wiped");
    assert!(fixture.driver.is_suspended());
    let hidden = fixture.submitted();
    assert_eq!(
        fixture.driver.set_background(true, now),
        NextWake::Unchanged
    );
    assert_eq!(fixture.driver.input(true, now), NextWake::Unchanged);
    fixture.driver.tick(now);
    assert_eq!(fixture.submitted(), hidden, "no frame while there");

    assert_eq!(fixture.driver.set_background(false, now), NextWake::Vsync);
    assert_eq!(seen.borrow().last(), Some(&Lifecycle::Active));
    fixture.driver.tick(now + FRAME_NS);
    assert!(fixture.submitted() > hidden);
    assert!(cached(&mut fixture) > 0, "laid out again");
}

#[test]
fn a_masked_frame_is_drawn_again_and_wiped() {
    let seen = Rc::default();
    let mut fixture = fixture_of(lifecycle_app(&seen));
    let before = fixture.submitted();
    fixture.driver.show_masked_frame();
    assert_eq!(fixture.submitted(), before, "nothing in the foreground");
    fixture.driver.set_background(true, FRAME_NS * 300);
    seen.borrow_mut().clear();
    let hidden = fixture.submitted();
    fixture.driver.show_masked_frame();
    assert_eq!(fixture.submitted(), hidden + 1);
    let painter = fixture.driver.core.app.text_painter_mut();
    assert_eq!(painter.cached_paragraphs(), 0, "wiped again");
    assert!(seen.borrow().is_empty(), "the app hears nothing of it");
    assert_eq!(
        fixture.driver.input(true, FRAME_NS * 301),
        NextWake::Unchanged
    );
}

/// Nothing changed, so the app would not draw that frame again by itself.
#[test]
fn a_kept_texts_unseen_frame_is_drawn_again() {
    let (_, log) = recording_log();
    let log: Log = Arc::new(log);
    let config = lifecycle_app(&Rc::default()).keep_text_in_background();
    let core = start_core(fonts(), &log, config).expect("the app builds");
    let (mut fake, probe) = FakeBackend::new();
    fake.unpresented = u32::MAX;
    let window = TestWindow {
        id: 1,
        backend_dropped: Arc::clone(&probe.was_dropped),
        queue: core.plugin_native(),
        log: Arc::clone(&log),
    };
    let mut driver = Driver::new(core, FlingCurve::Host, FIELD_KEYS, TestInput, log);
    let mut next = driver
        .configure(sized(0, 0), 0, &mut Some(window), move |_, _, _| {
            Ok::<_, RenderError>(Box::new(fake) as Box<dyn RenderBackend>)
        })
        .expect("the fake backend starts");
    for _ in 0..100 {
        if next == NextWake::Vsync {
            next = driver.tick(0);
        }
    }
    assert!(driver.is_at_rest());
    driver.set_background(true, FRAME_NS);
    let hidden = driver.core.submitted_frames();
    driver.show_masked_frame();
    assert_eq!(driver.core.submitted_frames(), hidden + 1);
    assert_eq!(driver.set_background(false, FRAME_NS * 2), NextWake::Vsync);
    driver.tick(FRAME_NS * 3);
    assert_eq!(
        driver.core.submitted_frames(),
        hidden + 2,
        "whole at the return"
    );
}
