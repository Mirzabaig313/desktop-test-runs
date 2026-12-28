//! The clipboard of the machine and a real window, with the test thread as the other app. The tests
//! share both, so each one holds the lock of `crate::window::one_at_a_time`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use framebind_core::PlatformRequest;
use framebind_host::host::Log;
use framebind_host::testing::recording_log;
use framebind_host::vsync_arm::NextWake;
use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::core::{PCWSTR, w};

use super::super::requests::{ClipAnswers, ClipRequests};
use super::super::win32::{CLOCK_OFFSET_NS, block_of, wipe};
use super::super::{CF_UNICODETEXT, CLIP_TIMER_ID, paste_text, paste_units};
use crate::event_loop::run::run_turn;
use crate::event_loop::waits::Waits;
use crate::wake::WakeLatch;
use crate::window::sizing::AskedSizes;
use crate::window::win32::{Window, declare_dpi_awareness, post_close, post_timer};
use crate::window::{Answer, WindowAsk, WindowClient, WindowEvent};

/// Only reached if the 60 s clear does not come.
const CLEAR_GUARD: Duration = Duration::from_secs(75);
/// Only reached if a clear near its deadline does not come.
const NEAR_GUARD: Duration = Duration::from_secs(10);
/// Half a second before the deadline.
const NEAR_DEADLINE_NS: i64 = 59_500_000_000;

/// What the client hands to the window, and what it is told.
#[derive(Default)]
struct Script {
    requests: ClipRequests,
    copied: Vec<u64>,
    pasted: Vec<usize>,
}

struct Client {
    script: Rc<RefCell<Script>>,
}

impl WindowClient for Client {
    fn event(&mut self, event: WindowEvent, _now_ns: i64) -> Answer {
        let ask = match event {
            WindowEvent::CloseAsked => WindowAsk::Close,
            _ => WindowAsk::Nothing,
        };
        Answer::new(NextWake::Nothing, ask)
    }

    fn take_clipboard(&mut self) -> ClipRequests {
        std::mem::take(&mut self.script.borrow_mut().requests)
    }

    fn clipboard_answers(&mut self, answers: ClipAnswers, _now_ns: i64) -> Answer {
        let mut script = self.script.borrow_mut();
        script.copied.extend(answers.copied);
        script
            .pasted
            .extend(answers.pasted.map(|pasted| pasted.units.len()));
        Answer::new(NextWake::Nothing, WindowAsk::Nothing)
    }

    fn close(self: Box<Self>) -> i32 {
        0
    }
}

struct Rig {
    window: Window,
    waits: Rc<Waits>,
    script: Rc<RefCell<Script>>,
    /// Ended after the window is gone.
    _apartment: Option<crate::start::win32::Apartment>,
    /// Has to be the last field: another test may make a window once it drops.
    _alone: MutexGuard<'static, ()>,
}

fn open() -> Rig {
    let alone = crate::window::one_at_a_time::real_window();
    assert!(declare_dpi_awareness(), "the process has another awareness");
    let waits = Rc::new(Waits::new().unwrap_or_else(|| panic!("no event or no timer")));
    let (_, log) = recording_log();
    let log: Log = Arc::new(log);
    let apartment = crate::start::win32::Apartment::enter(&log);
    let script = Rc::new(RefCell::new(Script::default()));
    let kept = Rc::clone(&script);
    let window = Window::open(
        "framebind-clipboard-test",
        AskedSizes::UNASKED,
        &waits,
        &log,
        |_| Box::new(Client { script: kept }),
    )
    .unwrap_or_else(|failure| panic!("no window: {failure:?}"));
    Rig {
        window,
        waits,
        script,
        _apartment: apartment,
        _alone: alone,
    }
}

impl Rig {
    /// The window carries `request` out after its client has returned.
    fn ask(&self, request: PlatformRequest) {
        let kept = self.script.borrow_mut().requests.take(request, None);
        assert!(kept.is_none());
        self.window.deliver(WindowEvent::Wake);
    }

    fn copy(&self, text: &str, sensitive: bool, serial: u64) {
        super::super::FAILED_STEP.with(|failed| failed.set(None));
        self.ask(PlatformRequest::Copy {
            text: text.to_owned(),
            sensitive,
            serial,
        });
        let confirmed = self.script.borrow().copied.last() == Some(&serial);
        if !confirmed {
            // Numbers and names only.
            let failed = super::super::FAILED_STEP.with(std::cell::Cell::take);
            eprintln!("copy_failed_step={failed:?}");
        }
        assert!(confirmed, "confirmed");
    }
}

/// Opens the clipboard without a window, as another app does.
fn other_app() -> OpenBoard {
    // SAFETY: without a window the clipboard is opened for this thread.
    unsafe { OpenClipboard(None) }.expect("the clipboard opens");
    OpenBoard
}

/// Closes the clipboard on drop.
struct OpenBoard;

impl OpenBoard {
    fn has(&self, format: u32) -> bool {
        // SAFETY: no pointer.
        unsafe { IsClipboardFormatAvailable(format) }.is_ok()
    }

    /// The `DWORD` of a registered format.
    fn dword(&self, name: PCWSTR) -> Option<u32> {
        // SAFETY: `name` is a NUL-terminated literal.
        let id = unsafe { RegisterClipboardFormatW(name) };
        // SAFETY: the clipboard is open, and the block is valid until it closes.
        let handle = unsafe { GetClipboardData(id) }.ok()?;
        let block = HGLOBAL(handle.0);
        // SAFETY: as above. Null is checked before the read.
        let at = unsafe { GlobalLock(block) }.cast::<u32>();
        // SAFETY: as above.
        let value = (!at.is_null() && unsafe { GlobalSize(block) } >= 4)
            // SAFETY: the block is locked, has at least 4 bytes, and is aligned for any type.
            .then(|| unsafe { at.read() });
        // SAFETY: locked once above.
        let _ = unsafe { GlobalUnlock(block) };
        value
    }

    /// The text's length in units. Reading our clip makes the window render it.
    fn text_len(&self) -> Option<usize> {
        // SAFETY: the clipboard is open.
        let handle = unsafe { GetClipboardData(CF_UNICODETEXT) }.ok()?;
        let block = HGLOBAL(handle.0);
        // SAFETY: the block is the clipboard's and valid while it stays open.
        let count = paste_units(unsafe { GlobalSize(block) })?;
        // SAFETY: as above.
        let at = unsafe { GlobalLock(block) }.cast::<u16>().cast_const();
        // SAFETY: the block is locked and holds `count` units.
        let text =
            (!at.is_null()).then(|| paste_text(unsafe { std::slice::from_raw_parts(at, count) }));
        // SAFETY: locked once above.
        let _ = unsafe { GlobalUnlock(block) };
        text.flatten().map(|text| text.len())
    }

    fn empty(&self) {
        // SAFETY: the clipboard is open.
        unsafe { EmptyClipboard() }.expect("emptied");
    }
}

impl Drop for OpenBoard {
    fn drop(&mut self) {
        // SAFETY: opened by `other_app`.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Runs the loop until the clipboard holds no text, and returns how long that took. The window
/// closes after `guard`, which fails the test.
fn run_until_cleared(rig: &Rig, guard: Duration) -> Duration {
    let latch = WakeLatch::new(rig.waits.wake_signal());
    let at = rig.window.window_ref();
    let (ended, end) = channel::<()>();
    let guard = std::thread::spawn(move || {
        if end.recv_timeout(guard) == Err(RecvTimeoutError::Timeout) {
            post_close(at);
        }
    });
    let start = Instant::now();
    while other_app().has(CF_UNICODETEXT) {
        let ran = run_turn(&rig.window, &rig.waits, &latch);
        if !ran {
            let trace = super::super::CLEAR_TRACE.with(|trace| trace.take());
            eprintln!("clear_trace={trace:?}");
        }
        assert!(ran, "not cleared");
    }
    let waited = start.elapsed();
    drop(ended);
    guard.join().unwrap_or_else(|_| panic!("the guard thread"));
    waited
}

/// Moves this thread's clipboard clock close to the clip's deadline, until it is dropped.
struct NearDeadline;

impl NearDeadline {
    /// Fires the clear's timer early. The window sets it again for the half second left.
    fn fire(rig: &Rig) -> NearDeadline {
        CLOCK_OFFSET_NS.with(|offset| offset.set(NEAR_DEADLINE_NS));
        assert!(post_timer(rig.window.window_ref(), CLIP_TIMER_ID));
        NearDeadline
    }
}

impl Drop for NearDeadline {
    fn drop(&mut self) {
        CLOCK_OFFSET_NS.with(|offset| offset.set(0));
    }
}

fn sequence() -> u32 {
    // SAFETY: no argument.
    unsafe { GetClipboardSequenceNumber() }
}

fn has_owner() -> bool {
    // SAFETY: no argument.
    unsafe { GetClipboardOwner() }.is_ok()
}

#[test]
fn a_sensitive_copy_places_the_history_and_monitor_formats() {
    let rig = open();
    rig.copy("hunter2", true, 1);
    let board = other_app();
    assert_eq!(board.dword(w!("CanIncludeInClipboardHistory")), Some(0));
    assert_eq!(board.dword(w!("CanUploadToCloudClipboard")), Some(0));
    assert!(
        board
            .dword(w!("ExcludeClipboardContentFromMonitorProcessing"))
            .is_some()
    );
    assert!(board.has(CF_UNICODETEXT));
    drop(board);
    drop(rig.window);
    assert!(!other_app().has(CF_UNICODETEXT), "the close clears it");
}

#[test]
fn a_delayed_render_keeps_the_clip_clearable() {
    let rig = open();
    rig.copy("hunter2", true, 1);
    let before = sequence();
    let board = other_app();
    assert_eq!(board.text_len(), Some(7), "rendered for the reader");
    drop(board);
    // Shows whether a render moves the sequence number.
    eprintln!("render_sequence before={before} after={}", sequence());
    rig.ask(PlatformRequest::ClearClipboard { serial: 1 });
    assert!(!other_app().has(CF_UNICODETEXT), "cleared after the render");
}

#[test]
fn a_plain_copy_stays_after_the_close() {
    let rig = open();
    rig.copy("plain", false, 2);
    assert_eq!(other_app().text_len(), Some(5));
    drop(rig.window);
    assert_eq!(other_app().text_len(), Some(5));
}

#[test]
fn another_apps_copy_is_never_cleared() {
    let rig = open();
    rig.copy("hunter2", true, 1);
    other_app().empty();
    assert!(!has_owner(), "the other app's empty clipboard");
    rig.ask(PlatformRequest::ClearClipboard { serial: 1 });
    let after = sequence();
    drop(rig.window);
    assert_eq!(
        sequence(),
        after,
        "neither the clear nor the close touched it"
    );
}

#[test]
fn our_own_paste_reads_our_secret() {
    let rig = open();
    rig.copy("hunter2", true, 1);
    rig.ask(PlatformRequest::Paste);
    assert_eq!(rig.script.borrow().pasted, [7]);
}

#[test]
fn the_timer_clears_a_rendered_clip() {
    let rig = open();
    rig.copy("hunter2", true, 1);
    let before = sequence();
    let board = other_app();
    assert_eq!(board.text_len(), Some(7), "rendered for the reader");
    drop(board);
    let rendered = sequence();
    let near = NearDeadline::fire(&rig);
    run_until_cleared(&rig, NEAR_GUARD);
    drop(near);
    // Shows whether the timer's clear moves the sequence number.
    eprintln!(
        "timer_clear_sequence before={before} rendered={rendered} cleared={}",
        sequence()
    );
}

#[test]
fn the_clip_is_gone_at_its_deadline() {
    let rig = open();
    rig.copy("hunter2", true, 1);
    let near = NearDeadline::fire(&rig);
    let waited = run_until_cleared(&rig, NEAR_GUARD);
    drop(near);
    assert!(
        waited >= Duration::from_millis(300),
        "{waited:?}: not before its time"
    );
}

#[test]
#[ignore = "waits the real 60 s; run on the Windows machine with --ignored"]
fn the_clip_is_gone_after_sixty_seconds() {
    let rig = open();
    rig.copy("hunter2", true, 1);
    let waited = run_until_cleared(&rig, CLEAR_GUARD);
    assert!(
        waited >= Duration::from_secs(59),
        "{waited:?}: not before its time"
    );
}

#[test]
fn a_refused_block_is_wiped() {
    let block = block_of(3, [0x61, 0x62, 0].into_iter()).expect("a block");
    wipe(block);
    // SAFETY: the block is ours and unlocked.
    let bytes = unsafe { GlobalSize(block) };
    assert!(bytes >= 6);
    // SAFETY: as above. Null is checked below.
    let at = unsafe { GlobalLock(block) }.cast::<u8>().cast_const();
    assert!(!at.is_null());
    // SAFETY: the block is locked and has `bytes` bytes.
    let all = unsafe { std::slice::from_raw_parts(at, bytes) };
    assert!(all.iter().all(|&byte| byte == 0), "every byte, slack too");
    // SAFETY: locked once above, then freed once.
    unsafe {
        let _ = GlobalUnlock(block);
        let _ = GlobalFree(Some(block));
    }
}
