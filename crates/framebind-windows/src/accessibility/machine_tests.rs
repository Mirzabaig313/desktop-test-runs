//! On Windows: a UI Automation client, on a thread of its own, reads an app in a real window as a
//! screen reader does. Narrator's speech and Accessibility Insights' rules are not run here.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use framebind_core::InputKind;
use framebind_host::AppConfig;
use framebind_host::host::Log;
use framebind_host::testing::recording_log;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationValuePattern, TreeScope_Descendants, UIA_ButtonControlTypeId, UIA_TextPatternId,
    UIA_ValuePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
use windows::core::HSTRING;

use super::tests::{SECRET, secret_app};
use crate::start::win32::run_window;

/// How long the client looks for the window and its elements.
const LOOK: Duration = Duration::from_secs(20);
/// How long the test waits for the client's answer once the window has closed.
const ANSWER: Duration = Duration::from_secs(5);

/// One element as the client read it.
#[derive(Debug)]
struct Seen {
    name: String,
    control_type: i32,
    password: bool,
    value: Option<String>,
    text: Option<String>,
}

/// Every element under the window titled `title`, read on a client thread in the
/// multithreaded apartment. Empty when none came in time. Whatever was read, the client then
/// closes the window (`close_window`), so the test never waits for ever.
fn read_window(title: &'static str) -> (Receiver<Vec<Seen>>, JoinHandle<()>) {
    let (sent, got) = channel();
    let client = std::thread::spawn(move || {
        let start = Instant::now();
        // SAFETY: this thread's own apartment, ended below on the same thread.
        let entered = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let seen = if entered { look(title) } else { Vec::new() };
        if entered {
            // SAFETY: the apartment this thread entered above.
            unsafe { CoUninitialize() };
        }
        let _ = sent.send(seen);
        close_window(title, start);
    });
    (got, client)
}

/// Posts `WM_CLOSE` to this test's window, found by its own title (each test has one, so no
/// other test's window is closed), until it is gone or `LOOK + ANSWER` after `start`. A window
/// that never came needs no close: `run_window` returned without one. The test joins this
/// thread, so no client of an earlier test is still closing windows when the next one starts.
fn close_window(title: &str, start: Instant) {
    while start.elapsed() < LOOK + ANSWER {
        // SAFETY: a title that lives through the call, and no class.
        let Ok(hwnd) = (unsafe { FindWindowW(None, &HSTRING::from(title)) }) else {
            return;
        };
        // SAFETY: the message carries nothing; a window that is gone is refused.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The window's elements, polled until some are found or [`LOOK`] is over.
fn look(title: &str) -> Vec<Seen> {
    let start = Instant::now();
    // SAFETY: an in-process server of Windows' own; the apartment is entered.
    let automation: Option<IUIAutomation> =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok();
    let Some(automation) = automation else {
        println!("no UI Automation client: CoCreateInstance failed");
        return Vec::new();
    };
    while start.elapsed() < LOOK {
        // SAFETY: a class we leave out and a title that lives through the call.
        if let Ok(window) = unsafe { FindWindowW(None, &HSTRING::from(title)) } {
            let seen = elements(&automation, window);
            if seen.len() > 1 {
                return seen;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("{title}: no window or no elements within {LOOK:?}");
    Vec::new()
}

/// The window's descendants, read through UI Automation.
fn elements(automation: &IUIAutomation, hwnd: HWND) -> Vec<Seen> {
    // SAFETY: COM calls on interfaces we hold, in this thread's apartment.
    unsafe {
        let Ok(root) = automation.ElementFromHandle(hwnd) else {
            return Vec::new();
        };
        let Ok(all) = automation.CreateTrueCondition() else {
            return Vec::new();
        };
        let Ok(found) = root.FindAll(TreeScope_Descendants, &all) else {
            return Vec::new();
        };
        let count = found.Length().unwrap_or(0);
        (0..count)
            .filter_map(|i| found.GetElement(i).ok())
            .map(|e| read(&e))
            .collect()
    }
}

/// What a screen reader reads of `e`.
///
/// # Safety
/// `e` is live, in this thread's apartment.
unsafe fn read(e: &IUIAutomationElement) -> Seen {
    // SAFETY: the caller's duty.
    unsafe {
        let value = e
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|p| p.CurrentValue())
            .ok()
            .map(|b| b.to_string());
        let text = e
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .and_then(|p| p.DocumentRange())
            .and_then(|r| r.GetText(-1))
            .ok()
            .map(|b| b.to_string());
        Seen {
            name: e.CurrentName().map(|b| b.to_string()).unwrap_or_default(),
            control_type: e.CurrentControlType().map(|t| t.0).unwrap_or(0),
            password: e.CurrentIsPassword().is_ok_and(|b| b.as_bool()),
            value,
            text,
        }
    }
}

/// Runs `config` in a real window titled `title` while the client reads it, and gives what it
/// read.
fn run_and_read(config: AppConfig, title: &'static str) -> Vec<Seen> {
    let _alone = crate::window::one_at_a_time::real_window();
    let (_, log) = recording_log();
    let errors: Log = Arc::new(log);
    let (got, client) = read_window(title);
    let ended = run_window(config, &errors, title, None);
    let seen = got
        .recv_timeout(LOOK + ANSWER)
        .expect("the client answers within its bound");
    client.join().expect("the client's thread ends");
    println!("{title}: ended {}, read {seen:#?}", ended.code);
    seen
}

#[test]
fn a_client_finds_the_gallerys_controls_by_name_and_role() {
    let config = AppConfig::new(framebind_gallery::gallery);
    let seen = run_and_read(config, "framebind-uia-gallery");
    assert!(seen.len() > 5, "the gallery's elements are read");
    let buttons = seen
        .iter()
        .filter(|s| s.control_type == UIA_ButtonControlTypeId.0 && !s.name.is_empty());
    assert!(buttons.count() > 0, "named buttons are found by role");
}

/// The field holds [`SECRET`]: masked or revealed, a client reads one bullet per character as its
/// value and text, and never the text.
fn a_password_reads_as_bullets(revealed: bool, title: &'static str) {
    let made = std::rc::Rc::default();
    let config = secret_app(InputKind::Secret { revealed }, &made);
    let seen = run_and_read(config, title);
    let field = seen.iter().find(|s| s.password).expect("a password field");
    let mask = "•".repeat(SECRET.len());
    assert_eq!(
        field.value.as_deref(),
        Some(mask.as_str()),
        "the value is the mask"
    );
    assert_eq!(
        field.text.as_deref(),
        Some(mask.as_str()),
        "the text is the mask"
    );
    for s in &seen {
        for read in [
            s.name.as_str(),
            s.value.as_deref().unwrap_or(""),
            s.text.as_deref().unwrap_or(""),
        ] {
            assert!(!read.contains(SECRET), "nothing reads the secret: {s:?}");
        }
    }
}

#[test]
fn a_masked_password_reads_as_bullets() {
    a_password_reads_as_bullets(false, "framebind-uia-masked");
}

#[test]
fn a_revealed_password_reads_as_bullets() {
    a_password_reads_as_bullets(true, "framebind-uia-revealed");
}
