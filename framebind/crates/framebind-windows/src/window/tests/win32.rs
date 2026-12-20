//! A real window, made, sized, shown and destroyed on the test's own thread. Every window goes
//! with its [`Window`], also when a test fails.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};

use framebind_host::host::Log;
use framebind_host::host::viewport::Viewport;
use framebind_host::testing::{WAIT, lines, recording_log};
use framebind_host::vsync_arm::NextWake;

use super::super::win32::{
    Window, WindowRef, client_size, declare_dpi_awareness, destroy_from_outside, forge_user_data,
    is_maximised, is_shown, is_window, maximise, post_close, send, set_outer_size,
};
use super::super::*;
use crate::background::AppMove;
use crate::event_loop::TimerSetting;
use crate::event_loop::run::{run_loop, run_turn};
use crate::event_loop::waits::Waits;
use crate::messages::window::WM_DPICHANGED;
use crate::wake::WakeLatch;

/// What the client was told, and what it answers.
#[derive(Default)]
struct Seen {
    events: Vec<WindowEvent>,
    /// Asked for at the first size.
    first: Option<WindowAsk>,
    /// Closes the window after this many ticks.
    ticks_left: Option<u32>,
    panics: bool,
    /// Whether the window was still there when the client closed.
    window_at_close: Option<bool>,
    /// How many times the client closed.
    closes: u32,
}

struct Client {
    seen: Rc<RefCell<Seen>>,
    window: WindowRef,
}

impl WindowClient for Client {
    fn event(&mut self, event: WindowEvent, _now_ns: i64) -> Answer {
        let mut seen = self.seen.borrow_mut();
        seen.events.push(event);
        assert!(!seen.panics, "the client panics");
        let ask = match event {
            WindowEvent::CloseAsked => WindowAsk::Close,
            WindowEvent::Sized(_) => seen.first.take().unwrap_or(WindowAsk::Nothing),
            _ => WindowAsk::Nothing,
        };
        let Some(left) = seen.ticks_left else {
            return Answer::new(NextWake::Nothing, ask);
        };
        if event == WindowEvent::Tick {
            seen.ticks_left = left.checked_sub(1);
        }
        match left {
            0 => Answer::new(NextWake::Nothing, WindowAsk::Close),
            _ => Answer::new(NextWake::Vsync, ask),
        }
    }

    fn close(self: Box<Self>) -> i32 {
        let mut seen = self.seen.borrow_mut();
        seen.window_at_close = Some(is_window(self.window));
        seen.closes += 1;
        0
    }
}

struct Rig {
    window: Window,
    waits: Rc<Waits>,
    seen: Rc<RefCell<Seen>>,
    lines: Arc<std::sync::Mutex<Vec<String>>>,
}

fn open(first: Option<WindowAsk>, ticks_left: Option<u32>) -> Rig {
    // Before the process's first window, whichever test makes it.
    assert!(declare_dpi_awareness(), "the process has another awareness");
    let seen = Rc::new(RefCell::new(Seen {
        first,
        ticks_left,
        ..Seen::default()
    }));
    let waits = Rc::new(Waits::new().unwrap_or_else(|| panic!("no event or no timer")));
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let client_seen = Rc::clone(&seen);
    let window = Window::open("framebind-test", &waits, &log, |window| {
        Box::new(Client {
            seen: client_seen,
            window,
        })
    });
    let window = window.unwrap_or_else(|failure| panic!("no window: {failure:?}"));
    Rig {
        window,
        waits,
        seen,
        lines: recorded,
    }
}

impl Rig {
    fn events(&self) -> Vec<WindowEvent> {
        std::mem::take(&mut self.seen.borrow_mut().events)
    }

    /// The sizes told since the last look.
    fn sizes(&self) -> Vec<Viewport> {
        let sized = |event: &WindowEvent| match event {
            WindowEvent::Sized(viewport) => Some(*viewport),
            _ => None,
        };
        self.events().iter().filter_map(sized).collect()
    }

    /// Runs the loop until the window closes. After [`WAIT`] another thread asks for the close,
    /// so a window that never ends its loop fails its test and does not hang.
    fn run(&self) -> i32 {
        let latch = WakeLatch::new(self.waits.wake_signal());
        let at = self.window.window_ref();
        let (ended, end) = channel::<()>();
        let guard = std::thread::spawn(move || {
            if end.recv_timeout(WAIT) == Err(RecvTimeoutError::Timeout) {
                post_close(at);
            }
        });
        let code = run_loop(&self.window, &self.waits, &latch);
        drop(ended);
        guard.join().unwrap_or_else(|_| panic!("the guard thread"));
        code
    }
}

#[test]
fn a_window_is_made_sized_and_destroyed() {
    let rig = open(None, None);
    let at = rig.window.window_ref();
    assert!(is_window(at));
    assert!(!is_shown(at), "it waits for its first frame");
    rig.window.start();
    let first = rig.sizes();
    let client = client_size(at);
    assert_eq!(first.len(), 1, "one size at the start");
    assert_eq!((first[0].width_px, first[0].height_px), client);
    assert!(client.0 > 0 && client.1 > 0, "{client:?}");
    assert!(first[0].scale >= 1.0, "{}", first[0].scale);

    set_outer_size(at, 400, 300);
    let after = rig.sizes();
    assert_eq!(after.len(), 1, "one size for one change");
    let client = client_size(at);
    assert_eq!((after[0].width_px, after[0].height_px), client);
    assert!(client.0 < 400 && client.1 < 300, "{client:?}: no frame");

    rig.window.close();
    assert!(!is_window(at));
    let stopped_first = rig.seen.borrow().window_at_close;
    assert_eq!(stopped_first, Some(true), "the client closes first");
    assert_eq!(rig.window.exit_code(), Some(0));
    assert_eq!(lines(&rig.lines).len(), usize::from(falls_back(&rig)));
}

/// Whether the machine has no compositor clock, which logs one line.
fn falls_back(rig: &Rig) -> bool {
    lines(&rig.lines)
        .iter()
        .any(|line| line == "limit=vsync_dwmflush")
}

#[test]
#[expect(unsafe_code, reason = "a surface no backend is made with")]
fn a_dropped_window_is_destroyed() {
    use framebind_render::vulkan::PlatformSurface;

    let rig = open(None, None);
    let at = rig.window.window_ref();
    // SAFETY: no backend is made with it.
    let surface = unsafe { at.surface() };
    assert_eq!(surface.instance_extensions(), [c"VK_KHR_win32_surface"]);
    drop(rig.window);
    assert!(!is_window(at));
    assert_eq!(rig.seen.borrow().window_at_close, Some(true));
}

#[test]
fn a_shown_window_minimises_and_returns() {
    let rig = open(Some(WindowAsk::Show(ShowAs::Shown)), None);
    let at = rig.window.window_ref();
    rig.window.start();
    assert!(is_shown(at));
    rig.events();
    rig.window.show(ShowAs::Minimised);
    let moves = |events: Vec<WindowEvent>| -> Vec<WindowEvent> {
        let is_move = |event: &WindowEvent| matches!(event, WindowEvent::Moved(_));
        events.into_iter().filter(is_move).collect()
    };
    let expected = [WindowEvent::Moved(AppMove::ToBackground)];
    assert_eq!(moves(rig.events()), expected);
    rig.window.show(ShowAs::Shown);
    let expected = [WindowEvent::Moved(AppMove::ToFront)];
    assert_eq!(moves(rig.events()), expected);
    rig.window.show(ShowAs::Hidden);
    assert!(!is_shown(at));
}

#[test]
fn a_maximised_window_stays_maximised() {
    let rig = open(Some(WindowAsk::Show(ShowAs::Shown)), None);
    let at = rig.window.window_ref();
    rig.window.start();
    maximise(at);
    rig.window.show(ShowAs::Shown);
    assert!(is_maximised(at), "shown again");
    rig.window.show(ShowAs::Minimised);
    rig.window.show(ShowAs::Shown);
    assert!(is_maximised(at), "back from the taskbar");
    assert!(is_shown(at));
}

#[test]
fn a_window_destroyed_from_outside_closes_once() {
    let rig = open(None, None);
    let at = rig.window.window_ref();
    rig.window.start();
    destroy_from_outside(at);
    assert!(!is_window(at));
    assert_eq!(rig.window.exit_code(), Some(0));
    rig.window.close();
    let seen = rig.seen.borrow();
    assert_eq!((seen.closes, seen.window_at_close), (1, Some(true)));
}

#[test]
fn a_forged_user_data_is_never_followed() {
    // Any process of the session can write the window's own number: nothing reads it.
    let rig = open(None, None);
    let at = rig.window.window_ref();
    rig.window.start();
    rig.events();
    for (forged, width) in [(8, 410), (-8, 420), (isize::MAX, 430)] {
        forge_user_data(at, forged);
        set_outer_size(at, width, 300);
    }
    assert_eq!(rig.sizes().len(), 3, "the window still finds its state");
    rig.window.close();
    assert!(!is_window(at));
    assert_eq!(rig.seen.borrow().closes, 1);
}

#[test]
fn ticks_reach_the_window_until_it_closes() {
    let rig = open(None, Some(5));
    rig.window.start();
    assert_eq!(rig.run(), 0);
    let events = rig.events();
    let ticks = events.iter().filter(|e| **e == WindowEvent::Tick).count();
    // The answer to the sixth tick, at none left, closes.
    assert_eq!(ticks, 6, "{} events", events.len());
    assert!(!is_window(rig.window.window_ref()));
}

#[test]
fn the_close_button_ends_the_loop() {
    let rig = open(None, None);
    rig.window.start();
    post_close(rig.window.window_ref());
    assert_eq!(rig.run(), 0);
    let asked = rig.events().contains(&WindowEvent::CloseAsked);
    assert!(asked);
}

#[test]
fn a_forged_dpi_address_is_harmless() {
    let rig = open(None, None);
    rig.window.start();
    let before = rig.sizes();
    // 192 dpi, with addresses nothing is at: null, the first page, the last bytes.
    for lparam in [0, 8, -8] {
        send(
            rig.window.window_ref(),
            WM_DPICHANGED,
            192 << 16 | 192,
            lparam,
        );
    }
    let after = rig.sizes();
    let scales = (before.len(), after.len(), after.first().map(|v| v.scale));
    assert_eq!(scales, (1, 1, Some(2.0)), "the scale is taken once");
}

#[test]
fn a_thread_of_the_process_sees_every_dpi() {
    // The first call declares it; every later one, from another test too, finds it declared.
    assert!(declare_dpi_awareness());
    assert!(declare_dpi_awareness());
}

#[test]
fn the_deadline_reaches_the_window() {
    let rig = open(None, None);
    rig.window.start();
    rig.events();
    assert!(rig.waits.set_timer(TimerSetting::Fire { due_100ns: -1 }));
    let latch = WakeLatch::new(|| {});
    // A message of the window's can end a turn before the timer does.
    for _ in 0..100 {
        assert!(run_turn(&rig.window, &rig.waits, &latch));
        let events = rig.events();
        if !events.is_empty() {
            assert_eq!(events, [WindowEvent::Deadline]);
            return;
        }
    }
    panic!("100 turns and no deadline");
}

#[test]
fn a_wake_reaches_the_window() {
    let rig = open(None, None);
    rig.window.start();
    rig.events();
    let latch = Arc::new(WakeLatch::new(rig.waits.wake_signal()));
    let hook = Arc::clone(&latch);
    let waking = std::thread::spawn(move || hook.wake());
    waking
        .join()
        .unwrap_or_else(|_| panic!("the waking thread"));
    for _ in 0..100 {
        assert!(run_turn(&rig.window, &rig.waits, &latch));
        let events = rig.events();
        if !events.is_empty() {
            assert_eq!(events, [WindowEvent::Wake], "one delivery");
            return;
        }
    }
    panic!("100 turns and no wake");
}

#[test]
fn a_panic_in_a_real_window_closes_it() {
    let rig = open(None, None);
    rig.window.start();
    let at = rig.window.window_ref();
    rig.seen.borrow_mut().panics = true;
    set_outer_size(at, 400, 300);
    assert!(!is_window(at));
    assert_eq!(
        rig.window.exit_code(),
        Some(framebind_host::driver::DISPATCH_PANIC_EXIT_CODE)
    );
    let lines = lines(&rig.lines);
    let panics = lines.iter().filter(|line| *line == "panic=wnd_proc");
    assert_eq!(panics.count(), 1, "{} lines", lines.len());
}
