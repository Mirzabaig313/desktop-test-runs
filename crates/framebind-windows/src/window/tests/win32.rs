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
    /// The input messages the client was told; it takes the wheel and Left, and nothing else.
    inputs: u32,
    /// The wheel's turns it was told.
    wheels: u32,
    /// The key messages it was told.
    keys: u32,
    /// The virtual keys that went down, and the units of the character messages, in order.
    pressed: Vec<u16>,
    units: Vec<usize>,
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

    fn input(&mut self, message: input::InputMessage, _now_ns: i64) -> input::InputAnswer {
        const VK_LEFT: u16 = 0x25;
        let mut seen = self.seen.borrow_mut();
        seen.inputs += 1;
        let taken = match message {
            input::InputMessage::Wheel { .. } => {
                seen.wheels += 1;
                true
            }
            input::InputMessage::Key { message, .. } => {
                seen.keys += 1;
                if !message.released {
                    seen.pressed.push(message.virtual_key);
                }
                message.virtual_key == VK_LEFT
            }
            input::InputMessage::Character { wparam, .. } => {
                seen.units.push(wparam);
                false
            }
            _ => false,
        };
        input::InputAnswer {
            taken,
            answer: Answer::new(NextWake::Unchanged, WindowAsk::Nothing),
        }
    }

    /// The beam, so the window's cursor is not the arrow any window shows.
    fn cursor(&self) -> framebind_core::Cursor {
        framebind_core::Cursor::Text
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
    /// The thread's COM apartment, as the start enters it: ended after the window is gone.
    _apartment: Option<crate::start::win32::Apartment>,
    /// Held until the window above is gone: fields drop in their order.
    _alone: std::sync::MutexGuard<'static, ()>,
}

fn open(first: Option<WindowAsk>, ticks_left: Option<u32>) -> Rig {
    // One real window at a time in the process; a test holds one rig at a time.
    let alone = crate::window::one_at_a_time::real_window();
    // Before the process's first window, whichever test makes it.
    assert!(declare_dpi_awareness(), "the process has another awareness");
    // As the start does: the first test's call takes it for the process.
    let _ = crate::input::win32::take_mouse_as_pointer();
    let seen = Rc::new(RefCell::new(Seen {
        first,
        ticks_left,
        ..Seen::default()
    }));
    let waits = Rc::new(Waits::new().unwrap_or_else(|| panic!("no event or no timer")));
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let apartment = crate::start::win32::Apartment::enter(&log);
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
        _apartment: apartment,
        _alone: alone,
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

/// Prints `direct_manipulation=` and whether the viewport was made. GitHub's machine has no
/// touchpad, so no contact comes: this proves the making, the release and the quiet pump only.
#[test]
fn the_manager_starts_and_ends_with_the_window() {
    use std::sync::atomic::Ordering;

    use crate::manipulation::win32::{LIVE_VIEWPORTS, UPDATES};

    let handlers = || crate::manipulation::handler::LIVE_HANDLERS.load(Ordering::Relaxed);
    let rig = open(None, Some(30));
    let refused = lines(&rig.lines)
        .iter()
        .any(|line| line == "limit=direct_manipulation");
    println!("direct_manipulation={}", !refused);
    assert!(!refused, "this Windows has DirectManipulation");
    assert_eq!(
        LIVE_VIEWPORTS.load(Ordering::Relaxed),
        1,
        "one viewport for the window"
    );
    assert_eq!(handlers(), 1, "one handler, held by the viewport's owner");
    let updates = UPDATES.load(Ordering::Relaxed);
    rig.window.start();
    assert_eq!(rig.run(), 0, "30 ticks, then the close");
    assert_eq!(
        UPDATES.load(Ordering::Relaxed),
        updates,
        "no contact, no Update on a tick"
    );
    assert!(!is_window(rig.window.window_ref()));
    assert_eq!(
        LIVE_VIEWPORTS.load(Ordering::Relaxed),
        0,
        "released with the window"
    );
    assert_eq!(handlers(), 0, "the handler's last reference went");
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

#[test]
fn a_made_up_pointer_message_reaches_no_client() {
    const WM_POINTERDOWN: u32 = 0x0246;
    let rig = open(None, None);
    rig.window.start();
    // A pointer id no device has, in range and in contact, with its first button: what any
    // process of the session can send.
    let made_up = 0x7777 | 0x0016 << 16;
    send(rig.window.window_ref(), WM_POINTERDOWN, made_up, 0);
    assert_eq!(
        rig.seen.borrow().inputs,
        0,
        "Windows does not know the pointer"
    );
    rig.window.close();
}

#[test]
fn alt_f4_closes() {
    const WM_SYSKEYDOWN: u32 = 0x0104;
    const VK_F4: u16 = 0x73;
    const VK_MENU: u16 = 0x12;
    /// One press, the scan code of F4, and Alt held (the context bit).
    const ALT_F4: isize = 1 | 0x3E << 16 | 1 << 29;
    let closed = |rig: &Rig| rig.window.exit_code().is_some();
    // First what any process can send: whether Windows reads the message's Alt bit or the keys
    // really held. Printed, not asserted: Microsoft does not say.
    let sent = open(Some(WindowAsk::Show(ShowAs::Shown)), None);
    sent.window.start();
    send(
        sent.window.window_ref(),
        WM_SYSKEYDOWN,
        usize::from(VK_F4),
        ALT_F4,
    );
    assert_eq!(sent.seen.borrow().keys, 1, "the client was asked first");
    pump_until(&sent, 10, closed);
    println!("sent_alt_f4_closes={}", closed(&sent));
    sent.window.close();
    // Gone, and its lock with it, before the next window.
    drop(sent);
    // Then the user's keys, to the window in front.
    let rig = open(Some(WindowAsk::Show(ShowAs::Shown)), None);
    rig.window.start();
    in_front_with_the_keys(&rig);
    let strokes = [
        (VK_MENU, false),
        (VK_F4, false),
        (VK_F4, true),
        (VK_MENU, true),
    ];
    assert!(
        crate::input::win32::user::keys(&strokes),
        "SendInput refused"
    );
    pump_until(&rig, 100, closed);
    assert!(rig.seen.borrow().keys >= 1, "the keys reached the client");
    let asked = rig.events().contains(&WindowEvent::CloseAsked);
    assert!(asked, "Windows turned the key it was left into the close");
    assert_eq!(
        rig.window.exit_code(),
        Some(0),
        "the client closed on the ask"
    );
}

/// Runs `turns` turns of the loop at most, each ended by the deadline timer 10 ms on if nothing
/// else comes first, until `done` holds: no turn waits for ever.
fn pump_until(rig: &Rig, turns: u32, done: impl Fn(&Rig) -> bool) {
    let latch = WakeLatch::new(|| {});
    for _ in 0..turns {
        if done(rig) {
            return;
        }
        assert!(rig.waits.set_timer(TimerSetting::Fire {
            due_100ns: -100_000
        }));
        if !run_turn(&rig.window, &rig.waits, &latch) {
            return;
        }
    }
}

/// The window brought to the front and the cursor put on the centre of its client area; prints
/// the window, the one in front and the one with the keyboard's focus.
fn in_front_with_the_cursor_inside(rig: &Rig) {
    use windows::Win32::Foundation::POINT;

    let at = rig.window.window_ref();
    let (width, height) = client_size(at);
    let corner = crate::input::win32::client_origin(at.hwnd()).expect("the client area's place");
    let centre = POINT {
        x: corner.x_px + (width / 2) as i32,
        y: corner.y_px + (height / 2) as i32,
    };
    crate::input::win32::user::front_with_cursor_at(at.hwnd(), centre);
    pump_until(rig, 20, |_| false);
    let (front, focus) = crate::input::win32::user::front_and_focus();
    println!(
        "window={:?} foreground={front:?} focus={focus:?}",
        at.hwnd()
    );
}

/// As [`in_front_with_the_cursor_inside`], for keys: the test fails here unless the window is in
/// front with the keyboard's focus, where the keys it sends go.
fn in_front_with_the_keys(rig: &Rig) {
    in_front_with_the_cursor_inside(rig);
    let hwnd = rig.window.window_ref().hwnd();
    let (front, focus) = crate::input::win32::user::front_and_focus();
    assert_eq!(front, hwnd, "the window is in front");
    assert_eq!(focus, hwnd, "the window has the keyboard's focus");
}

#[test]
fn the_wheel_reaches_the_app() {
    let rig = open(Some(WindowAsk::Show(ShowAs::Shown)), None);
    rig.window.start();
    in_front_with_the_cursor_inside(&rig);
    assert!(crate::input::win32::user::wheel(120), "SendInput refused");
    pump_until(&rig, 100, |rig| rig.seen.borrow().wheels > 0);
    println!("wheel_message={:#x}", crate::window::seen::last_wheel());
    assert_eq!(rig.seen.borrow().wheels, 1, "one turn of the wheel");
    rig.window.close();
}

#[test]
fn the_cursor_is_set() {
    const IDC_IBEAM: u16 = 32513;
    let rig = open(Some(WindowAsk::Show(ShowAs::Shown)), None);
    rig.window.start();
    let before = crate::window::seen::cursor_messages();
    in_front_with_the_cursor_inside(&rig);
    assert!(crate::input::win32::user::nudge(), "SendInput refused");
    let beam = |_: &Rig| crate::input::win32::user::cursor_shows(IDC_IBEAM);
    pump_until(&rig, 100, beam);
    let came = crate::window::seen::cursor_messages() > before;
    println!("set_cursor_over_client={came}");
    assert!(
        crate::input::win32::user::cursor_shows(IDC_IBEAM),
        "the beam shows"
    );
    rig.window.close();
}

#[test]
fn alt_left_taken_starts_no_menu_loop() {
    const VK_MENU: u16 = 0x12;
    const VK_LEFT: u16 = 0x25;
    const VK_ESCAPE: u16 = 0x1B;
    let rig = open(Some(WindowAsk::Show(ShowAs::Shown)), None);
    rig.window.start();
    in_front_with_the_keys(&rig);
    let before = crate::window::seen::menu_loops();
    // A menu loop is modal and would hold this thread: another thread ends one with Escape.
    let (finished, finish) = channel::<()>();
    let guard = std::thread::spawn(move || {
        if finish.recv_timeout(WAIT) == Err(RecvTimeoutError::Timeout) {
            let _ = crate::input::win32::user::keys(&[(VK_ESCAPE, false), (VK_ESCAPE, true)]);
        }
    });
    let strokes = [
        (VK_MENU, false),
        (VK_LEFT, false),
        (VK_LEFT, true),
        (VK_MENU, true),
    ];
    assert!(
        crate::input::win32::user::keys(&strokes),
        "SendInput refused"
    );
    pump_until(&rig, 50, |_| false);
    drop(finished);
    guard.join().unwrap_or_else(|_| panic!("the guard thread"));
    assert_eq!(crate::window::seen::menu_loops(), before, "no menu loop");
    let keys = rig.seen.borrow().keys;
    println!("keys_told={keys}");
    assert!(keys >= 1, "the keys reached the client");
    rig.window.close();
}

#[test]
fn text_sent_as_unicode_reaches_the_client() {
    const VK_PACKET: u16 = 0xE7;
    let rig = open(Some(WindowAsk::Show(ShowAs::Shown)), None);
    rig.window.start();
    in_front_with_the_keys(&rig);
    // A letter, one past ASCII and one past U+FFFF: four units.
    let text = "a\u{e4}\u{1f600}";
    let units: Vec<usize> = text.encode_utf16().map(usize::from).collect();
    assert!(
        crate::input::win32::user::unicode(text),
        "SendInput refused"
    );
    pump_until(&rig, 100, |rig| {
        rig.seen.borrow().units.len() >= units.len()
    });
    let seen = rig.seen.borrow();
    assert_eq!(seen.units, units, "each unit once, in order");
    assert_eq!(seen.pressed, vec![VK_PACKET; units.len()]);
    drop(seen);
    rig.window.close();
}

/// On the PC: the window is kept out of captures before it is first shown, with the value its
/// build takes. The Snipping Tool's own view is checked by eye.
#[test]
fn display_affinity_hides_the_window_from_capture() {
    use crate::security::win32::{display_affinity_of, os_build};
    use crate::security::{ALLOW_SCREENSHOTS, display_affinity};

    let rig = open(None, None);
    let at = rig.window.window_ref();
    let build = os_build();
    let affinity = display_affinity_of(at.hwnd());
    println!(
        "build={build} affinity={affinity:x?} lines={:?}",
        lines(&rig.lines)
    );
    assert!(
        build >= 17763,
        "a build of Windows 10 1809 or later: {build}"
    );
    assert!(!is_shown(at), "set before the window shows");
    assert_eq!(affinity, Some(display_affinity(build, ALLOW_SCREENSHOTS)));
    let refused = lines(&rig.lines);
    assert!(
        !refused.iter().any(|line| line.starts_with("warning=")),
        "{refused:?}"
    );
}

/// On the PC: every setting is read, on a thread that is a single-threaded apartment as the
/// window's is (`UISettings` is WinRT). Only whether each was read is printed, never its value.
/// The theme's registry values exist only once a user chose a theme, so they are printed and not
/// required.
#[test]
fn the_system_settings_are_read() {
    let (_, log) = recording_log();
    let log: Log = Arc::new(log);
    let _apartment = crate::start::win32::Apartment::enter(&log).expect("an apartment");
    let readings = crate::settings::win32::read();
    println!(
        "theme_read={} transparency_read={} high_contrast_read={} client_area_animation_read={} \
         text_scale_read={} energy_saver_read={}",
        readings.apps_use_light_theme.is_some(),
        readings.enable_transparency.is_some(),
        readings.high_contrast_flags.is_some(),
        readings.client_area_animation.is_some(),
        readings.text_scale.is_some(),
        readings.system_status_flag.is_some(),
    );
    assert!(readings.high_contrast_flags.is_some());
    assert!(readings.client_area_animation.is_some());
    assert!(readings.text_scale.is_some(), "UISettings");
    assert!(readings.system_status_flag.is_some());
}

/// On the PC: the text size's event is registered for a real window, and the handler's post,
/// made from another thread, reaches the window's client as a settings change on the window's
/// thread.
#[test]
fn the_text_scale_message_reads_the_settings_again() {
    let rig = open(None, None);
    let at = rig.window.window_ref();
    let hwnd = at.hwnd().0.expose_provenance().cast_signed();
    let watch = crate::settings::win32::TextScaleWatch::new(hwnd);
    println!("text_scale_watch={}", watch.is_some());
    assert!(watch.is_some(), "UISettings' event refused");
    let _ = rig.events();
    // The handler's post, from another thread as WinRT's pool calls it.
    std::thread::spawn(move || crate::settings::win32::post_text_scale(hwnd))
        .join()
        .unwrap_or_else(|_| panic!("the posting thread"));
    rig.waits.run_messages();
    assert_eq!(rig.events(), [WindowEvent::SettingsChanged]);
}

/// On the PC: the limit lines this machine's build writes at start, printed.
#[test]
fn the_start_lines_of_this_build() {
    use crate::security::win32::os_build;
    use crate::security::{ALLOW_SCREENSHOTS, start_lines};

    let build = os_build();
    let lines = start_lines(build, ALLOW_SCREENSHOTS);
    println!("build={build} start_lines={lines:?}");
    assert!(build >= 17763, "{build}");
}

/// On the PC: the energy saver's notification registers for a real window, on its thread.
#[test]
fn the_energy_saver_notification_registers() {
    let rig = open(None, None);
    let hwnd = rig
        .window
        .window_ref()
        .hwnd()
        .0
        .expose_provenance()
        .cast_signed();
    let watch = crate::settings::win32::PowerWatch::new(hwnd);
    println!("energy_saver_watch={}", watch.is_some());
    assert!(watch.is_some(), "RegisterPowerSettingNotification refused");
}
