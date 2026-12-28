//! The half over the real notification center of a Mac or of an iPhone simulator, for the app of
//! `App.swift`, which calls the functions here and then reads the system's own lists. `run.sh`
//! builds both and runs them; nobody has to look.
#![cfg(target_vendor = "apple")]

use std::ffi::{CStr, c_char};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use framebind_core::plugin::{PluginError, Writer};
use framebind_plugin_live_update::platform::{ACCESS, END_ALL, SHOW as SHOW_LIVE};
use framebind_plugin_live_update_apple::LiveUpdateHalf;
use framebind_plugin_notifications::platform::{ABILITIES, CLEAR, REMOVE, SCHEDULE, SHOW};
use framebind_plugin_notifications_apple::NotificationsHalf;
use framebind_test::plugin::half::{CallTicket, HalfDriver};

static NOTES: OnceLock<HalfDriver> = OnceLock::new();
static LIVE: OnceLock<HalfDriver> = OnceLock::new();

/// A call that did what it was asked, one that the user's settings refused, and one that failed.
const DONE: i32 = 0;
const OFF: i32 = 1;
const FAILED: i32 = -1;
/// No answer within a minute.
const HANGS: i32 = -2;

fn notes() -> &'static HalfDriver {
    NOTES.get().expect("notes_start was called")
}

fn live() -> &'static HalfDriver {
    LIVE.get_or_init(|| HalfDriver::new(Arc::new(LiveUpdateHalf::new())))
}

fn code(answer: Result<Vec<u8>, PluginError>) -> i32 {
    match answer.as_deref() {
        Ok([] | [0]) => DONE,
        Ok([1]) => OFF,
        _ => failed(&answer),
    }
}

/// `run.sh` prints this beside the report. An answer holds no text of a notification.
fn failed(answer: &Result<Vec<u8>, PluginError>) -> i32 {
    eprintln!("a call was answered {answer:?}");
    FAILED
}

/// The answer to `call`. A busy simulator can take longer than the driver's own 10 seconds, which
/// this says: no call of the half's takes so long by itself.
fn wait_for(call: &CallTicket) -> i32 {
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(60) {
        if let Some(answer) = call.try_answer() {
            if asked.elapsed() > Duration::from_secs(10) {
                eprintln!("a call took {} ms", asked.elapsed().as_millis());
            }
            return code(answer);
        }
        thread::sleep(Duration::from_millis(2));
    }
    HANGS
}

/// # Safety
///
/// `text` is a C string that lives through the call.
unsafe fn read<'a>(text: *const c_char) -> &'a str {
    // SAFETY: the caller's word.
    let text = unsafe { CStr::from_ptr(text) };
    text.to_str().expect("the app's own words")
}

fn request(
    id: u32,
    title: &str,
    after_ms: Option<u32>,
    is_silent: bool,
    is_hidden: bool,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1).u32(id);
    if let Some(after_ms) = after_ms {
        w.u32(after_ms);
    }
    w.str("default").none().u8(u8::from(!is_silent)).str(title);
    w.some().str("Some text").u32(0);
    w.u8(if is_hidden { 0 } else { 2 });
    w.finish()
}

/// Makes the half, as a host does. Main thread, before the launch ends.
#[unsafe(no_mangle)]
pub extern "C" fn notes_start() {
    let made = NOTES.set(HalfDriver::new(Arc::new(NotificationsHalf::new())));
    assert!(made.is_ok(), "called once");
}

/// Shows one, and returns once the half posted it. Its answer comes a second later, so a failure is
/// told and a success is `DONE`.
///
/// # Safety
///
/// `title` is a C string that lives through the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn notes_show(
    id: u32,
    title: *const c_char,
    is_silent: bool,
    is_hidden: bool,
) -> i32 {
    // SAFETY: this function's own condition.
    let title = unsafe { read(title) };
    let show = notes().call(SHOW, request(id, title, None, is_silent, is_hidden));
    notes().wait_for_calls();
    show.try_answer().map_or(DONE, code)
}

/// Shows one and returns at once.
///
/// # Safety
///
/// `title` is a C string that lives through the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn notes_post(id: u32, title: *const c_char) {
    // SAFETY: this function's own condition.
    let title = unsafe { read(title) };
    let _answer = notes().call(SHOW, request(id, title, None, false, false));
}

/// # Safety
///
/// `title` is a C string that lives through the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn notes_schedule(id: u32, title: *const c_char, after_ms: u32) -> i32 {
    // SAFETY: this function's own condition.
    let title = unsafe { read(title) };
    let request = request(id, title, Some(after_ms), false, false);
    wait_for(&notes().call(SCHEDULE, request))
}

#[unsafe(no_mangle)]
pub extern "C" fn notes_remove(id: u32) -> i32 {
    wait_for(&notes().call(REMOVE, id.to_le_bytes().to_vec()))
}

#[unsafe(no_mangle)]
pub extern "C" fn notes_clear() -> i32 {
    wait_for(&notes().call(CLEAR, Vec::new()))
}

/// Clears and returns at once.
#[unsafe(no_mangle)]
pub extern "C" fn notes_begin_clear() {
    let _answer = notes().call(CLEAR, Vec::new());
}

/// Whether the half says that it tells the app of taps.
#[unsafe(no_mangle)]
pub extern "C" fn notes_tells_taps() -> bool {
    notes().call(ABILITIES, Vec::new()).answer() == Ok(vec![1, 0, 1, 1, 1, 1])
}

/// Closes the half as a host does, and returns once it closed.
#[unsafe(no_mangle)]
pub extern "C" fn notes_close() {
    notes().close();
    notes().wait_for_hooks();
}

/// Shows a live update, which is a notification here: the app has no Live Activities.
///
/// # Safety
///
/// `title` is a C string that lives through the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn live_show(id: u32, title: *const c_char) -> i32 {
    let mut w = Writer::new();
    // SAFETY: this function's own condition.
    w.u32(id).str(unsafe { read(title) }).none().none();
    w.u8(0).none().u8(2).u32(120_000);
    let show = live().call(SHOW_LIVE, w.finish());
    live().wait_for_calls();
    show.try_answer()
        .map_or(DONE, |answer| match answer.as_deref() {
            Ok([0, ..]) => DONE,
            Ok([1, ..]) => OFF,
            _ => failed(&answer),
        })
}

#[unsafe(no_mangle)]
pub extern "C" fn live_end_all() -> i32 {
    wait_for(&live().call(END_ALL, Vec::new()))
}

/// The first call of a run, which takes away what an earlier one left.
#[unsafe(no_mangle)]
pub extern "C" fn live_access() -> i32 {
    let access = live().call(ACCESS, Vec::new()).answer();
    if access.is_ok() {
        DONE
    } else {
        failed(&access)
    }
}

/// A quit as the Mac host makes one: it tells the half to close and waits for nothing.
#[unsafe(no_mangle)]
pub extern "C" fn live_begin_close() {
    live().close();
}

#[unsafe(no_mangle)]
pub extern "C" fn live_close() {
    live().close();
    live().wait_for_hooks();
}
