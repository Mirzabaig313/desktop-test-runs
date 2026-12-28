//! The window client over the gallery, with a fake backend and fake calls of Windows.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use std::rc::Rc;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf};
use framebind_core::{BuildCx, FlingCurve, Modifiers, Signal, View, effect, on_window_close};
use framebind_host::AppConfig;
use framebind_host::driver::BackendChoice;
use framebind_host::driver::testing::{FRAME_NS, TestWindow};
use framebind_host::driver::{DISPATCH_PANIC_EXIT_CODE, start_core};
use framebind_host::host::Log;
use framebind_host::host::viewport::Viewport;
use framebind_host::testing::{Call, FakeBackend, Probe, heap, lines, recording_log};
use framebind_host::vsync_arm::NextWake;
use framebind_render::backend::RenderBackend;
use framebind_render::geometry::Size;
use framebind_render::renderer_config::{BackendPreference, RendererConfig};

use super::{ClientCalls, DriverClient, NO_DEVICE_EXIT_CODE};
use crate::backend_choice::{Refusal, StartOrder};
use crate::background::{AppMove, Background, WM_WTSSESSION_CHANGE};
use crate::held_backend::Release;
use crate::input::{FIELD_KEYS, WindowsInput};
use crate::messages::window::WM_SIZE;
use crate::settings::Readings;
use crate::test_support::fonts;
use crate::window::{ShowAs, WindowAsk, WindowClient, WindowEvent};
use framebind_host::driver::check::{
    CHECK_POLL_MS, CHECK_REST_WINDOW_MS, CHECK_SETTLE_MS, CheckRun,
};

/// Only reached by a hang.
const WAIT: Duration = Duration::from_secs(10);

/// Vulkan starts with the fake backend unless `vulkan` is false. Direct3D is not built.
struct FakeCalls {
    backend: Mutex<Option<FakeBackend>>,
    vulkan: bool,
    released: Mutex<Sender<()>>,
    on_release: Mutex<Receiver<()>>,
    /// How many times the close waited.
    waits: Arc<AtomicUsize>,
    /// The client said that no backend started.
    no_backend: Rc<Cell<bool>>,
    cpu_ticks: Cell<u64>,
    /// The system's settings.
    readings: Rc<Cell<Readings>>,
}

impl ClientCalls<TestWindow> for FakeCalls {
    fn make_backend(
        &self,
        choice: BackendChoice,
        _window: &TestWindow,
        _size: Size,
        _config: &RendererConfig,
    ) -> Result<Box<dyn RenderBackend>, Refusal> {
        match choice {
            BackendChoice::Vulkan if self.vulkan => {
                let fake = self.backend.lock().expect("lock").take();
                Ok(Box::new(fake.expect("one backend")))
            }
            BackendChoice::Vulkan | BackendChoice::Direct3D11 | BackendChoice::Warp => {
                Err(Refusal::NotBuilt)
            }
        }
    }

    fn no_backend(&self) {
        self.no_backend.set(true);
    }

    fn release_signal(&self) -> Box<dyn Fn() + Send + Sync> {
        let released = Mutex::new(self.released.lock().expect("lock").clone());
        Box::new(move || {
            let _ = released.lock().expect("lock").send(());
        })
    }

    /// Waits for the signal, as the wait on Windows does.
    fn wait_released(&self, release: &Release) {
        self.waits.fetch_add(1, Ordering::SeqCst);
        let on_release = self.on_release.lock().expect("lock");
        while !release.is_released() {
            on_release.recv_timeout(WAIT).expect("the backend goes");
        }
    }

    fn cpu_ticks(&self) -> Option<u64> {
        Some(self.cpu_ticks.get())
    }

    fn read_settings(&self) -> Readings {
        self.readings.get()
    }
}

struct Rig {
    client: Box<DriverClient<TestWindow, FakeCalls>>,
    logged: Arc<Mutex<Vec<String>>>,
    probe: Probe,
    waits: Arc<AtomicUsize>,
    no_backend: Rc<Cell<bool>>,
    readings: Rc<Cell<Readings>>,
}

fn rig_with(vulkan: bool, check: Option<CheckRun>) -> Rig {
    rig_of(AppConfig::new(framebind_gallery::gallery), vulkan, check)
}

fn rig_of(config: AppConfig, vulkan: bool, check: Option<CheckRun>) -> Rig {
    let (logged, log) = recording_log();
    let log: Log = Arc::new(log);
    let core = start_core(fonts(), &log, config).expect("the app builds");
    let (fake, probe) = FakeBackend::new();
    let window = TestWindow::new(
        1,
        Arc::clone(&probe.was_dropped),
        core.plugin_native(),
        Arc::clone(&log),
    );
    let driver =
        crate::accessibility::driver(core, FlingCurve::Host, FIELD_KEYS, WindowsInput::new(), log);
    let (released, on_release) = mpsc::channel();
    let waits = Arc::default();
    let no_backend = Rc::default();
    let calls = FakeCalls {
        backend: Mutex::new(Some(fake)),
        vulkan,
        released: Mutex::new(released),
        on_release: Mutex::new(on_release),
        waits: Arc::clone(&waits),
        no_backend: Rc::clone(&no_backend),
        cpu_ticks: Cell::new(0),
        readings: Rc::default(),
    };
    let readings = Rc::clone(&calls.readings);
    let order = StartOrder::new(BackendPreference::Default, None);
    let client = Box::new(DriverClient::new(driver, window, calls, order, check));
    Rig {
        client,
        logged,
        probe,
        waits,
        no_backend,
        readings,
    }
}

fn rig() -> Rig {
    rig_with(true, None)
}

fn sized(width_px: u32, height_px: u32, scale: f32) -> WindowEvent {
    WindowEvent::Sized(Viewport {
        width_px,
        height_px,
        scale,
    })
}

const AT: i64 = FRAME_NS * 300;

#[test]
fn the_first_size_draws_and_asks_to_show() {
    let mut rig = rig();
    let answer = rig.client.event(sized(1024, 720, 1.0), 0);
    assert_eq!(answer.ask, WindowAsk::Show(ShowAs::Shown));
    assert!(!rig.no_backend.get());
    assert!(
        rig.client.driver.core.submitted_frames() >= 1,
        "drawn first"
    );
    assert_eq!(
        lines(&rig.logged),
        [
            "render_fallback=Direct3D11 reason=NotBuilt",
            "render_backend=Vulkan"
        ]
    );
    let again = rig.client.event(sized(800, 600, 1.0), AT);
    assert_eq!(again.ask, WindowAsk::Nothing, "shown once");
    assert_eq!(again.next, NextWake::Vsync);
}

#[test]
fn the_window_scale_reaches_the_app() {
    let mut rig = rig();
    let _ = rig.client.event(sized(2048, 1440, 2.0), 0);
    assert_eq!(rig.client.driver.core.density(), 2.0);
    let moved = rig.client.event(sized(2048, 1440, 1.5), AT);
    assert_eq!(moved.next, NextWake::Vsync, "a new scale at the same size");
    assert_eq!(rig.client.driver.core.density(), 1.5);
}

#[test]
fn no_backend_closes_with_the_device_code() {
    let mut rig = rig_with(false, None);
    let answer = rig.client.event(sized(1024, 720, 1.0), 0);
    assert_eq!(answer.ask, WindowAsk::Close);
    let start_lines: Vec<String> = lines(&rig.logged)
        .into_iter()
        .filter(|line| !line.starts_with("window_dropped"))
        .collect();
    assert_eq!(
        start_lines,
        [
            "render_fallback=Direct3D11 reason=NotBuilt",
            "render_fallback=Vulkan reason=NotBuilt",
            "render_error=NotBuilt",
        ]
    );
    assert!(rig.no_backend.get(), "the start tells the user");
    let later = rig.client.event(WindowEvent::Wake, AT);
    assert_eq!(later.ask, WindowAsk::Close, "every answer asks for it");
    assert_eq!(rig.client.close(), NO_DEVICE_EXIT_CODE);
    assert_eq!(rig.waits.load(Ordering::SeqCst), 0, "nothing to wait for");
}

#[test]
fn the_close_button_only_asks() {
    let mut rig = rig();
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let answer = rig.client.event(WindowEvent::CloseAsked, AT);
    assert_eq!(answer.ask, WindowAsk::Close);
    assert_eq!(answer.next, NextWake::Unchanged);
    assert_eq!(
        rig.client.driver.exit_code(),
        None,
        "the close sets the code"
    );
    assert!(!rig.client.driver.is_closed());
}

#[test]
fn the_close_drops_the_backend_on_the_render_thread() {
    let mut rig = rig();
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let Rig {
        client,
        probe,
        waits,
        logged,
        ..
    } = rig;
    assert_eq!(client.close(), 0);
    assert_eq!(waits.load(Ordering::SeqCst), 1, "one wait for the drop");
    let dropped_on = probe.dropped.recv_timeout(WAIT).expect("dropped once");
    assert_eq!(dropped_on, "framebind-render");
    assert_eq!(
        lines(&logged).last().map(String::as_str),
        Some("window_dropped backend_dropped=true queue_closed=true"),
        "the window outlives the backend and the queue"
    );
}

#[test]
fn an_earlier_code_wins_at_the_close() {
    let mut rig = rig();
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    rig.client.driver.finish(DISPATCH_PANIC_EXIT_CODE);
    assert_eq!(rig.client.close(), DISPATCH_PANIC_EXIT_CODE);
}

/// Its `close` waits until the test drops the other end.
struct StuckHalf(Mutex<Receiver<()>>);

impl PlatformHalf for StuckHalf {
    fn channel(&self) -> Channel {
        Channel::plain("test.half")
    }

    fn call(&self, call: HalfCall) {
        drop(call);
    }

    fn close(&self) {
        let _ = self.0.lock().expect("go lock").recv_timeout(WAIT);
    }
}

#[test]
fn the_sessions_end_waits_for_the_halves_once() {
    let (go, stuck) = mpsc::channel();
    let config =
        AppConfig::new(framebind_gallery::gallery).platform_half(StuckHalf(Mutex::new(stuck)));
    let mut rig = rig_of(config, true, None);
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let late = |logged: &Mutex<Vec<String>>| {
        let logged = lines(logged);
        logged
            .iter()
            .filter(|line| *line == "plugin_half_close=late")
            .count()
    };
    let answer = rig.client.event(WindowEvent::SessionEnded, AT);
    assert_eq!(
        late(&rig.logged),
        1,
        "waited to the bound before it answers"
    );
    assert_eq!(answer.next, NextWake::Deadline { delay_ms: 0 });
    assert_eq!(answer.ask, WindowAsk::Nothing);
    assert!(!rig.client.driver.is_closed(), "the rest is the loop's");
    assert_eq!(
        rig.waits.load(Ordering::SeqCst),
        0,
        "no wait for the renderer"
    );
    let next = rig.client.event(WindowEvent::Deadline, AT);
    assert_eq!(next.ask, WindowAsk::Close);
    assert_eq!(rig.client.close(), 0);
    assert_eq!(late(&rig.logged), 1, "the close waits for nothing twice");
    drop(go);
}

/// Windows can end the process as soon as the message is answered.
#[test]
fn the_app_gets_its_last_call_before_the_sessions_end_is_answered() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&calls);
    let config = AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let foreground = cx.env().foreground;
            on_window_close(move |hold| {
                let was_shown = foreground.get_untracked();
                std::thread::spawn(move || {
                    seen.lock().expect("no test panicked").push(was_shown);
                    drop(hold);
                });
            });
            cx.element()
        }
    });
    let mut rig = rig_of(config, true, None);
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let _ = rig.client.event(WindowEvent::SessionEnded, AT);
    assert_eq!(*calls.lock().expect("no test panicked"), [false]);
    rig.client.close();
    assert_eq!(calls.lock().expect("no test panicked").len(), 1);
}

/// The gallery, with its `Env::foreground` for the test to read.
fn watched_gallery(kept: &Rc<Cell<Option<Signal<bool>>>>) -> AppConfig {
    let kept = Rc::clone(kept);
    AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            kept.set(Some(cx.env().foreground));
            framebind_gallery::gallery().build(cx)
        }
    })
}

#[test]
fn the_background_masks_and_suspends() {
    let kept = Rc::default();
    let mut rig = rig_of(watched_gallery(&kept), true, None);
    let foreground = kept.get().expect("the root was built");
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let away = rig
        .client
        .event(WindowEvent::Moved(AppMove::ToBackground), AT);
    assert_eq!(away.next, NextWake::Nothing, "no tick, no deadline");
    assert!(rig.client.driver.is_suspended());
    let app = rig.client.driver.core.app_mut();
    assert!(
        !app.update(|| foreground.get_untracked()),
        "the app is told"
    );
    let back = rig
        .client
        .event(WindowEvent::Moved(AppMove::ToFront), AT * 2);
    assert_eq!(back.next, NextWake::Vsync);
    assert!(!rig.client.driver.is_suspended());
    let app = rig.client.driver.core.app_mut();
    assert!(app.update(|| foreground.get_untracked()));
}

#[test]
fn losing_the_focus_ends_the_input() {
    use crate::keys::route::KeyStep;
    use crate::messages::character::WM_CHAR;

    let mut rig = rig();
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let keys = &mut rig.client.driver.shell_input.keys;
    let high = keys.character(WM_CHAR, 0xD83D, 1, Modifiers::default());
    assert_eq!(high, Some(KeyStep::Stop), "a kept half");
    let _ = rig.client.event(WindowEvent::InputLost, AT);
    let keys = &mut rig.client.driver.shell_input.keys;
    let low = keys.character(WM_CHAR, 0xDE02, 1, Modifiers::default());
    assert_eq!(low, Some(KeyStep::PassOn), "the half was forgotten");
}

#[test]
fn the_page_colour_paints_until_a_frame_is_presented() {
    let mut rig = rig();
    let page = rig.client.background().expect("a colour before any frame");
    let core = &rig.client.driver.core;
    assert_eq!(page, core.page_color(core.page_dark()));
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    rig.probe
        .drawn
        .recv_timeout(WAIT)
        .expect("the first frame is drawn");
    wait_presented(&rig.client);
    assert_eq!(rig.client.background(), None, "the frame covers the window");
}

/// The count goes up right after the draw that the probe saw.
fn wait_presented(client: &DriverClient<TestWindow, FakeCalls>) {
    for _ in 0..10_000_000 {
        let presented = client.driver.core.presented_frames();
        if presented != 0 && presented != u64::MAX {
            return;
        }
        std::thread::yield_now();
    }
    panic!("nothing was presented");
}

#[test]
fn a_check_waits_for_a_frame_then_rests_then_closes() {
    let mut rig = rig_with(true, Some(CheckRun::new()));
    let early = rig.client.event(WindowEvent::Check, 0);
    assert_eq!(
        early.ask,
        WindowAsk::CheckIn {
            delay_ms: CHECK_POLL_MS
        },
        "no frame yet"
    );
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    rig.probe
        .drawn
        .recv_timeout(WAIT)
        .expect("the first frame is drawn");
    wait_presented(&rig.client);
    settle(&mut rig.client);
    let settling = rig.client.event(WindowEvent::Check, AT);
    assert_eq!(
        settling.ask,
        WindowAsk::CheckIn {
            delay_ms: CHECK_SETTLE_MS
        }
    );
    let rest = rig.client.event(WindowEvent::Check, AT);
    assert_eq!(
        rest.ask,
        WindowAsk::CheckIn {
            delay_ms: CHECK_REST_WINDOW_MS
        }
    );
    let end = rig.client.event(WindowEvent::Check, AT * 2);
    assert_eq!(end.ask, WindowAsk::Close);
    let logged = lines(&rig.logged);
    assert!(logged.iter().any(|l| l.starts_with("presented=")));
    assert_eq!(
        logged.last().map(String::as_str),
        Some("rest_frames=0 rest_cpu_ticks=0")
    );
}

/// Answers the client's ticks until it wants none, then waits for the last frame.
fn settle(client: &mut DriverClient<TestWindow, FakeCalls>) {
    let mut now = FRAME_NS;
    for _ in 0..200 {
        if !client.driver.is_at_rest() {
            let _ = client.event(WindowEvent::Tick, now);
            now += FRAME_NS;
        }
    }
    for _ in 0..10_000_000 {
        let core = &client.driver.core;
        if core.presented_frames() >= core.submitted_frames() {
            return;
        }
        std::thread::yield_now();
    }
    panic!("a frame was never presented");
}

#[test]
fn without_a_check_its_timer_does_nothing() {
    let mut rig = rig();
    assert_eq!(
        rig.client.event(WindowEvent::Check, 0).ask,
        WindowAsk::Nothing
    );
}

#[test]
fn a_steady_tick_makes_no_heap_operation() {
    let mut rig = rig();
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    settle(&mut rig.client);
    let _serial = heap::exclusive();
    let armed = rig.client.driver.input(true, AT);
    assert_eq!(armed, NextWake::Vsync);
    let ops = heap::ops_here(|| {
        let _ = rig.client.event(WindowEvent::Tick, AT + FRAME_NS);
        let _ = rig.client.background();
    });
    assert_eq!(ops, 0, "a tick, its answer and the background's read");
}

fn key_input(msg: u32, virtual_key: u16, mods: Modifiers) -> crate::window::input::InputMessage {
    let message = crate::messages::key::key(msg, usize::from(virtual_key), 1).expect("a key");
    crate::window::input::InputMessage::Key {
        message,
        mods,
        base: None,
    }
}

#[test]
fn a_key_the_app_takes_is_answered_and_others_go_to_windows() {
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_SYSKEYDOWN: u32 = 0x0104;
    const VK_TAB: u16 = 0x09;
    const VK_F4: u16 = 0x73;
    let mut rig = rig();
    let early = rig
        .client
        .input(key_input(WM_KEYDOWN, VK_TAB, Modifiers::default()), 0);
    assert!(!early.taken, "no window size, no input");
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let tab = rig
        .client
        .input(key_input(WM_KEYDOWN, VK_TAB, Modifiers::default()), AT);
    assert!(tab.taken, "the focus moves");
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    let alt_f4 = rig.client.input(key_input(WM_SYSKEYDOWN, VK_F4, alt), AT);
    assert!(!alt_f4.taken, "Windows closes the window");
}

#[test]
fn a_pointer_message_is_answered_by_the_window() {
    use crate::messages::pointer::{PointerInput, WM_POINTERUPDATE, pointer};
    use crate::window::input::{InputMessage, Samples};

    let mut rig = rig();
    let message = pointer(WM_POINTERUPDATE, 1 | 0x0002 << 16, 0).expect("a pointer message");
    let mut samples = Samples::new();
    samples.push(PointerInput {
        pointer_type: 4,
        x_px: 10.0,
        y_px: 10.0,
        client_px: (1024.0, 720.0),
        time_ns: AT,
    });
    let hover = InputMessage::Pointer { message, samples };
    assert!(
        !rig.client.input(hover, 0).taken,
        "no window size, no input"
    );
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    assert!(rig.client.input(hover, AT).taken);
}

#[test]
fn input_after_the_app_ended_asks_for_the_close() {
    let mut rig = rig();
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    rig.client.driver.finish(5);
    let answer = rig
        .client
        .input(key_input(0x0100, 0x09, Modifiers::default()), AT);
    assert_eq!(answer.answer.ask, WindowAsk::Close);
}

/// Purges that keep no scene, which the move to the background sends. Read them once the render
/// thread has stopped.
fn wiping_purges(probe: &Probe) -> usize {
    let calls = probe.calls.lock().expect("lock");
    calls
        .iter()
        .filter(|call| {
            matches!(
                call,
                Call::Purge {
                    keep_last: false,
                    ..
                }
            )
        })
        .count()
}

/// Read them once the render thread has stopped.
fn purges(probe: &Probe) -> usize {
    let calls = probe.calls.lock().expect("lock");
    calls
        .iter()
        .filter(|call| matches!(call, Call::Purge { .. }))
        .count()
}

/// Moves the app to the background with a message of Windows, then closes it.
fn background_by(msg: u32, wparam: usize) {
    let kept = Rc::default();
    let mut rig = rig_of(watched_gallery(&kept), true, None);
    let foreground = kept.get().expect("the root was built");
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let to = Background::new().message(msg, wparam, 0);
    assert_eq!(to, Some(AppMove::ToBackground));
    let away = rig
        .client
        .event(WindowEvent::Moved(AppMove::ToBackground), AT);
    assert_eq!(away.next, NextWake::Nothing, "no tick, no deadline");
    let app = rig.client.driver.core.app_mut();
    assert!(!app.update(|| foreground.get_untracked()), "masked");
    let Rig { client, probe, .. } = rig;
    let _ = client.close();
    assert_eq!(purges(&probe), 1, "purged, and the close adds none");
    assert_eq!(wiping_purges(&probe), 1, "the purge keeps no last scene");
}

#[test]
fn minimise_masks_wipes_and_purges() {
    const SIZE_MINIMIZED: usize = 1;
    background_by(WM_SIZE, SIZE_MINIMIZED);
}

#[test]
fn a_session_lock_masks_wipes_and_purges() {
    const WTS_SESSION_LOCK: usize = 7;
    background_by(WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK);
}

#[test]
fn the_close_runs_the_background_sequence_first() {
    let mut rig = rig();
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let Rig { client, probe, .. } = rig;
    let _ = client.close();
    assert_eq!(purges(&probe), 1);
}

/// An effect panics when the app goes to the background.
fn panics_on_leave() -> AppConfig {
    AppConfig::new(|| {
        |cx: &mut BuildCx| {
            let foreground = cx.env().foreground;
            effect(move || assert!(foreground.get(), "the app's own panic"));
            framebind_gallery::gallery().build(cx)
        }
    })
}

/// The panic goes on only after the backend is gone and the driver is finished.
#[test]
fn a_panic_in_the_background_sequence_does_not_stop_the_close() {
    let mut rig = rig_of(panics_on_leave(), true, None);
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let Rig {
        client,
        probe,
        waits,
        ..
    } = rig;
    let closed = catch_unwind(AssertUnwindSafe(|| client.close()));
    assert!(closed.is_err(), "the window's guard still sees it");
    assert_eq!(wiping_purges(&probe), 1);
    assert_eq!(
        waits.load(Ordering::SeqCst),
        1,
        "the backend's drop waited for"
    );
}

/// An app that counts what it could save from: the move to the background and its last call.
fn counts_saves(saves: &Rc<Cell<u32>>, panics_on_leave: bool) -> AppConfig {
    let saves = Rc::clone(saves);
    AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            let foreground = cx.env().foreground;
            let left = Rc::clone(&saves);
            effect(move || {
                if !foreground.get() {
                    assert!(!panics_on_leave, "the app's own panic");
                    left.set(left.get() + 1);
                }
            });
            on_window_close(move |_| saves.set(saves.get() + 1));
            cx.element()
        }
    })
}

/// The app could save a half-changed state over a good file.
#[test]
fn a_panic_gives_no_last_call() {
    for panicked in [false, true] {
        let saves = Rc::new(Cell::new(0));
        let mut rig = rig_of(counts_saves(&saves, false), true, None);
        let _ = rig.client.event(sized(1024, 720, 1.0), 0);
        if panicked {
            rig.client.panicked();
        }
        let code = rig.client.close();
        let expected = if panicked {
            (0, DISPATCH_PANIC_EXIT_CODE)
        } else {
            (2, 0)
        };
        assert_eq!((saves.get(), code), expected);
    }
}

#[test]
fn a_panic_on_the_way_out_gives_no_last_call() {
    let saves = Rc::new(Cell::new(0));
    let mut rig = rig_of(counts_saves(&saves, true), true, None);
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let closed = catch_unwind(AssertUnwindSafe(|| rig.client.close()));
    assert!(closed.is_err());
    assert_eq!(saves.get(), 0);
}

#[test]
fn low_memory_clears_caches_without_a_purge() {
    let kept = Rc::default();
    let mut rig = rig_of(watched_gallery(&kept), true, None);
    let foreground = kept.get().expect("the root was built");
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let answer = rig.client.event(WindowEvent::LowMemory, AT);
    assert_eq!(answer.ask, WindowAsk::Nothing);
    let app = rig.client.driver.core.app_mut();
    assert!(app.update(|| foreground.get_untracked()), "not masked");
    assert!(!rig.client.driver.is_suspended());
    let Rig { client, probe, .. } = rig;
    let _ = client.close();
    assert_eq!(purges(&probe), 1, "the close's own: low memory sent none");
}

/// The gallery, with its `Env::system_dark` for the test to read.
fn dark_watched_gallery(kept: &Rc<Cell<Option<Signal<bool>>>>) -> AppConfig {
    let kept = Rc::clone(kept);
    AppConfig::new(move || {
        move |cx: &mut BuildCx| {
            kept.set(Some(cx.env().system_dark));
            framebind_gallery::gallery().build(cx)
        }
    })
}

#[test]
fn a_setting_change_reaches_the_app() {
    let kept = Rc::default();
    let mut rig = rig_of(dark_watched_gallery(&kept), true, None);
    let dark = kept.get().expect("the root was built");
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let read = |rig: &mut Rig| {
        rig.client
            .driver
            .core
            .app_mut()
            .update(|| dark.get_untracked())
    };
    assert!(!read(&mut rig), "light at start");
    rig.readings.set(Readings {
        apps_use_light_theme: Some(0),
        ..Readings::default()
    });
    let answer = rig.client.event(WindowEvent::SettingsChanged, AT);
    assert_eq!(answer.ask, WindowAsk::Nothing);
    assert!(read(&mut rig), "dark once read again");
    assert_eq!(
        rig.client.title_dark(),
        Some(rig.client.driver.core.page_dark())
    );
}

#[test]
fn a_session_end_masks_before_it_is_answered() {
    let kept = Rc::default();
    let mut rig = rig_of(watched_gallery(&kept), true, None);
    let foreground = kept.get().expect("the root was built");
    let _ = rig.client.event(sized(1024, 720, 1.0), 0);
    let _ = rig.client.event(WindowEvent::SessionEnded, AT);
    let app = rig.client.driver.core.app_mut();
    assert!(!app.update(|| foreground.get_untracked()), "masked at once");
    let Rig { client, probe, .. } = rig;
    let _ = client.close();
    assert_eq!(
        purges(&probe),
        1,
        "the session's end purged; the close adds none"
    );
}
