//! The calls against this Windows. All but the first are ignored: they need a desktop with
//! Explorer, and show an icon for a moment. The one named `by_hand` needs a person.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::Writer;
use framebind_plugin_live_update::platform::{END, END_ALL, SHOW};
use framebind_test::plugin::half::HalfDriver;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{NIF_INFO, NIF_REALTIME, NIF_TIP, NIIF_RESPECT_QUIET_TIME};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
    WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::w;

use super::apartment::Apartment;
use super::*;
use crate::half::LiveUpdateHalf;
use crate::tray_rules::Taskbar;
use crate::tray_surface::Balloon;

const NOTICE: Notice<'static> = Notice {
    tip: "Framebind test",
    balloon: Balloon::Keep,
};

/// Held while a test shows a window: an app has one, and the lookup finds the first of the process.
static ONE_WINDOW: Mutex<()> = Mutex::new(());

/// A visible window of this program, on the thread that made it, and its only one.
struct TestWindow(
    HWND,
    #[expect(dead_code, reason = "held until the window is gone")] MutexGuard<'static, ()>,
);

impl TestWindow {
    fn show() -> TestWindow {
        let only = ONE_WINDOW.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the class is Windows' own and the texts are literals with a NUL; no pointer is
        // handed over.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Framebind live update test"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                100,
                100,
                480,
                240,
                None,
                None,
                None,
                None,
            )
        };
        TestWindow(window.expect("a window"), only)
    }

    fn window(&self) -> Window {
        Window::of(self.0)
    }

    /// Handles this thread's messages until `is_over` says so.
    fn run_until(&self, is_over: impl Fn() -> bool) {
        while !is_over() {
            let mut message = MSG::default();
            // SAFETY: `message` is this frame's, and is dispatched on the thread it came to.
            unsafe {
                while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&raw const message);
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: the window is this thread's own.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Puts this thread in the multithreaded apartment and takes it out again; false when it is in
/// another one.
fn can_be_multithreaded() -> bool {
    // SAFETY: no reserved pointer is passed, and the entry is taken back below, on this thread.
    let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if result.is_ok() {
        // SAFETY: one for the entry above.
        unsafe { CoUninitialize() };
    }
    result.is_ok()
}

/// Runs `test` on a thread of its own, whose apartment is nobody else's.
fn on_new_thread(test: impl FnOnce() + Send + 'static) {
    thread::spawn(test).join().expect("the test's thread");
}

#[test]
fn a_calls_texts_are_cut_flagged_and_ended() {
    let long = "a".repeat(300);
    let data = |balloon| {
        let mut data = icon::IconData::of(HWND::default());
        assert_eq!(data.0.uFlags.0, 0, "without a notice it changes nothing");
        data.put(&Notice {
            tip: &long,
            balloon,
        });
        data
    };
    let filled = |field: &[u16]| field.iter().take_while(|unit| **unit != 0).count();
    let kept = data(Balloon::Keep);
    assert_eq!(kept.0.uFlags, NIF_TIP);
    assert_eq!(filled(&kept.0.szTip), 127);
    assert_eq!(kept.0.szInfo, [0; 256]);
    let empty = data(Balloon::Empty);
    assert_eq!(empty.0.uFlags, NIF_TIP | NIF_INFO);
    assert_eq!(empty.0.szInfo, [0; 256]);
    let raised = data(Balloon::Raise(&long));
    assert_eq!(raised.0.uFlags, NIF_TIP | NIF_INFO | NIF_REALTIME);
    assert_eq!(raised.0.dwInfoFlags, NIIF_RESPECT_QUIET_TIME);
    assert_eq!(filled(&raised.0.szInfo), 255);
    assert_eq!(raised.0.szInfoTitle, [0; 64]);
}

#[test]
fn a_calls_texts_are_wiped() {
    // "secret" as UTF-16.
    let (_, freed) = framebind_test::free_spy::watch("s\0e\0c\0r\0e\0t\0", || {
        for balloon in [Balloon::Keep, Balloon::Raise("a secret")] {
            icon::IconData::of(HWND::default()).put(&Notice {
                tip: "a secret",
                balloon,
            });
        }
    });
    assert_eq!(freed, 0, "no block is freed with a text in it");
}

#[test]
#[ignore = "enters COM apartments of this Windows"]
fn an_apartment_is_left_at_its_drop_and_by_a_panic() {
    on_new_thread(|| {
        let outer = Apartment::enter().expect("a new thread");
        let inner = Apartment::enter().expect("the same kind again");
        drop(inner);
        assert!(!can_be_multithreaded(), "one entry is left");
        drop(outer);
        assert!(can_be_multithreaded(), "no entry is left");
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _apartment = Apartment::enter().expect("a new entry");
            panic!("inside the apartment");
        }));
        assert!(result.is_err());
        assert!(can_be_multithreaded());
    });
}

#[test]
#[ignore = "enters COM apartments of this Windows"]
fn an_apartment_of_other_code_stays_as_it_is() {
    on_new_thread(|| {
        // SAFETY: no reserved pointer is passed, and the entry is taken back below.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        assert!(result.is_ok());
        drop(Apartment::enter().expect("COM is there"));
        // One entry too few would leave the thread with none, free for another kind.
        let is_still_multithreaded = {
            // SAFETY: as above; an entry that succeeded is taken back at once.
            let other = unsafe {
                CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED)
            };
            if other.is_ok() {
                // SAFETY: one for the entry above.
                unsafe { CoUninitialize() };
            }
            other.is_err()
        };
        // SAFETY: one for the first entry.
        unsafe { CoUninitialize() };
        assert!(is_still_multithreaded);
    });
}

#[test]
#[ignore = "reads this machine's registry"]
fn the_build_is_a_number() {
    let build = build::current_build().expect("a build");
    let build = String::from_utf16(&build).expect("a text");
    assert!(build.parse::<u32>().is_ok(), "{build}");
}

#[test]
#[ignore = "shows a window for a moment"]
fn the_apps_window_is_found_and_known_until_it_is_gone() {
    let window = TestWindow::show();
    let handle = window.window();
    assert_eq!(WindowsTray.app_window(), Some(handle));
    assert!(WindowsTray.is_ours(handle));
    drop(window);
    assert!(!WindowsTray.is_ours(handle));
    assert_ne!(WindowsTray.app_window(), Some(handle));
}

/// What a removal relies on: a second icon is refused, and the calls after a deletion are too.
#[test]
#[ignore = "shows an icon in the notification area for a moment"]
fn an_icon_is_added_found_changed_and_deleted() {
    assert_eq!(icon::taskbar(), Taskbar::Answers, "this needs Explorer");
    let window = TestWindow::show();
    let handle = window.window();
    let tray = WindowsTray;
    let no = Err(Refusal::Refused);
    assert_eq!(tray.find_icon(handle), no, "none yet");
    assert_eq!(tray.delete_icon(handle), no);
    assert_eq!(tray.change_icon(handle, &NOTICE), no);
    assert_eq!(tray.add_icon(handle, NOTICE.tip), Ok(()));
    assert_eq!(tray.add_icon(handle, NOTICE.tip), no, "one at a time");
    assert_eq!(tray.find_icon(handle), Ok(()));
    assert_eq!(tray.change_icon(handle, &NOTICE), Ok(()));
    assert_eq!(tray.delete_icon(handle), Ok(()));
    assert_eq!(tray.find_icon(handle), no);
}

/// The host can destroy its window before the half closes. A Windows that dropped the icon by itself
/// refuses the deletion, which is as good.
#[test]
#[ignore = "shows an icon in the notification area for a moment"]
fn an_icon_whose_window_is_gone_is_gone_after_its_deletion() {
    let window = TestWindow::show();
    let handle = window.window();
    assert_eq!(WindowsTray.add_icon(handle, NOTICE.tip), Ok(()));
    drop(window);
    let deleted = WindowsTray.delete_icon(handle);
    let found = WindowsTray.find_icon(handle);
    assert_eq!(found, Err(Refusal::Refused), "the deletion: {deleted:?}");
}

#[test]
#[ignore = "shows a bar on the taskbar for a moment"]
fn a_button_takes_each_bar() {
    let window = TestWindow::show();
    let handle = window.window();
    window.run_until({
        let started = std::time::Instant::now();
        // The taskbar makes the button a moment after the window shows.
        move || started.elapsed() > Duration::from_secs(1)
    });
    on_new_thread(move || {
        for bar in [
            Bar::Indeterminate,
            Bar::At {
                value: 40,
                max: 100,
            },
            Bar::None,
        ] {
            assert_eq!(WindowsTray.set_bar(handle, bar), Ok(()), "{bar:?}");
        }
        assert!(can_be_multithreaded(), "the apartment is left");
    });
}

/// A show of live update `id` with a text and progress, in the lock-screen mode `mode`.
fn show(id: u32, title: &str, mode: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(id).str(title).some().str("The balloon's text").none();
    w.u8(2).u32(40).u32(100).none();
    let mut payload = w.finish();
    payload.extend_from_slice(mode);
    payload.extend_from_slice(&120_000_u32.to_le_bytes());
    payload
}

/// Answers of shows, with what they are for.
type Answers = Vec<(
    &'static str,
    Result<Vec<u8>, framebind_core::plugin::PluginError>,
)>;

/// The steps a person follows are in the README. `tests/kept-titles.ps1` looks for its titles.
#[test]
#[ignore = "needs a person who looks at the taskbar for a minute and a half"]
fn by_hand() {
    let window = TestWindow::show();
    let steps = thread::spawn(|| {
        let driver = HalfDriver::new(Arc::new(LiveUpdateHalf::new()));
        let look = || thread::sleep(Duration::from_secs(15));
        let mut answers: Answers = Vec::new();
        look();
        let shown = driver.call(SHOW, show(1, "1: fbtitle hidden", &[0]));
        look();
        answers.push(("step 1", shown.answer()));
        let shown = driver.call(SHOW, show(2, "2: fbtitle shown", &[2]));
        look();
        answers.push(("step 2", shown.answer()));
        answers.push((
            "step 3",
            driver.call(END, 2_u32.to_le_bytes().to_vec()).answer(),
        ));
        look();
        let shown = driver.call(SHOW, show(3, "3: fbtitle again", &[2]));
        look();
        answers.push(("step 4", shown.answer()));
        answers.push(("step 5", driver.call(END_ALL, Vec::new()).answer()));
        look();
        driver.close();
        driver.wait_for_hooks();
        answers
    });
    window.run_until(|| steps.is_finished());
    let answers = steps.join().expect("the steps end");
    // Shown with promotion unsupported; an end has an empty answer.
    let (shown, ended) = (Ok(vec![0, 3]), Ok(Vec::new()));
    let expected = [&shown, &shown, &ended, &shown, &ended];
    for ((step, answer), expected) in answers.iter().zip(expected) {
        assert_eq!(answer, expected, "{step}");
    }
}

/// An icon that has a title at its end, as no live update has: the script must find this one, or
/// it cannot find any.
#[test]
#[ignore = "leaves a title in this user's registry, for the script to find"]
fn by_hand_control() {
    let window = TestWindow::show();
    let handle = window.window();
    let title = "0: fbcontrol title";
    assert_eq!(WindowsTray.add_icon(handle, title), Ok(()));
    let started = std::time::Instant::now();
    window.run_until(move || started.elapsed() > Duration::from_secs(5));
    assert_eq!(WindowsTray.delete_icon(handle), Ok(()));
}
