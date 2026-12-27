//! The user: calls the app's class as Windows does for a click, and reads what the app wrote down.

use std::fs;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use framebind_plugin_notifications_desktop::forget_registration;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CLSIDFromString, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Notifications::INotificationActivationCallback;
use windows::core::{GUID, HSTRING, PCWSTR, Result, w};

use super::app::{APP_ID, end_all, folder};

/// How long Windows and the app may take for a step. A hang guard only.
const MAX_STEP: Duration = Duration::from_secs(30);

/// Longer than two taps are apart.
const AFTER_A_TURN: Duration = Duration::from_millis(400);

/// Ends every app and takes the notes and the keys away, after a failure too.
struct Cleanup;

impl Drop for Cleanup {
    fn drop(&mut self) {
        if folder().exists() {
            end_all();
            thread::sleep(Duration::from_secs(1));
        }
        let forgotten = forget_registration(APP_ID);
        if thread::panicking() {
            println!("notes:\n{}", notes().join("\n"));
        } else {
            forgotten.expect("nothing of the test's is left");
            fs::remove_dir_all(folder()).expect("removed");
        }
    }
}

pub fn run() {
    forget_registration(APP_ID).expect("nothing of an earlier run's");
    let _ = fs::remove_dir_all(folder());
    fs::create_dir(folder()).expect("a folder");
    let _cleanup = Cleanup;
    // SAFETY: no reserved pointer is passed. The entry lasts as long as this thread, the program's.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .expect("a use of COM");
    for (name, step) in [
        ("an app that listens is called", an_app_that_listens as fn()),
        ("an app that does not listen", an_app_that_does_not_listen),
        ("an app that Windows starts", an_app_that_windows_starts),
        ("two copies, and a close during calls", two_copies),
        ("no process stays", no_process_stays),
    ] {
        step();
        println!("tap_server: {name} ... ok");
    }
    println!("tap_server: all steps ... ok");
}

/// The lines of the notes.
fn notes() -> Vec<String> {
    let notes = fs::read_to_string(folder().join("notes.txt")).unwrap_or_default();
    notes.lines().map(str::to_owned).collect()
}

/// The lines that start with `start`.
fn lines(start: &str) -> Vec<String> {
    let mut lines = notes();
    lines.retain(|line| line.starts_with(start));
    lines
}

fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < MAX_STEP, "{what}: {:?}", notes());
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for(line: &str) {
    wait_until(line, || notes().iter().any(|note| note == line));
}

/// Starts a copy by hand, and waits until it posted.
fn start(kind: &str) -> Child {
    let program = std::env::current_exe().expect("a program");
    let app = Command::new(program).arg(kind).spawn().expect("a copy");
    wait_for(&format!("posted {}", app.id()));
    app
}

fn end(mut app: Child) {
    let own_end = folder().join(format!("close-{}", app.id()));
    fs::write(own_end, "").expect("a file");
    let status = app.wait().expect("its end");
    assert!(status.success(), "{status}: {:?}", notes());
}

/// The app's class, as the registry names it.
fn class() -> GUID {
    let key = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{APP_ID}"));
    let mut units = [0_u16; 64];
    let mut size = u32::try_from(size_of_val(&units)).expect("a small text");
    // SAFETY: the names end in a NUL and live past the call. `units` is a live block of `size` bytes
    // and `size` a live `u32`, both this frame's.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            w!("CustomActivator"),
            RRF_RT_REG_SZ,
            None,
            Some(units.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    assert_eq!(read, ERROR_SUCCESS);
    // SAFETY: the value came with a NUL at its end, as `RegGetValueW` sees to.
    unsafe { CLSIDFromString(PCWSTR(units.as_ptr())) }.expect("a class id")
}

/// The object that Windows makes for a click. Where no program serves the class, one is started.
fn activator() -> Result<INotificationActivationCallback> {
    let class = class();
    // SAFETY: `class` is this frame's, and the thread is in an apartment (`run`, `two_copies`).
    unsafe { CoCreateInstance(&raw const class, None, CLSCTX_LOCAL_SERVER) }
}

fn call(activator: &INotificationActivationCallback, launch: &str) -> Result<()> {
    // SAFETY: both texts end in a NUL and live past the call.
    unsafe { activator.Activate(&HSTRING::from(APP_ID), &HSTRING::from(launch), &[]) }
}

fn click(launch: &str) {
    let activator = activator().expect("the app's class");
    call(&activator, launch).expect("the app takes the click");
}

fn an_app_that_listens() {
    let app = start("--by-hand");
    let pid = app.id();
    click("1;3;7");
    wait_for(&format!("tap {pid} 3 7"));
    let long = "1;3;7".repeat(2_000);
    for bad in [
        "",
        "1",
        "1;24;7",
        "1;3;7;9",
        "1;+3;7",
        "1; 3;7",
        "2;3;7",
        "1;3;4294967296",
        &long,
    ] {
        click(bad);
    }
    let activator = activator().expect("the app's class");
    // SAFETY: the app id ends in a NUL and lives past the call; a null launch text is allowed.
    let bare = unsafe { activator.Activate(&HSTRING::from(APP_ID), PCWSTR::null(), &[]) };
    bare.expect("a click with no text");
    // SAFETY: as above. The text is half a character before its NUL.
    let half = unsafe {
        let units = [u16::from(b'1'), 0xD800, 0];
        activator.Activate(&HSTRING::from(APP_ID), PCWSTR(units.as_ptr()), &[])
    };
    half.expect("a click with no UTF-16");
    thread::sleep(AFTER_A_TURN);
    click("1;5;9");
    wait_for(&format!("tap {pid} 5 9"));
    assert_eq!(lines("tap ").len(), 2, "{:?}", notes());
    assert_eq!(lines("start ").len(), 1, "no second copy");
    end(app);
}

fn an_app_that_does_not_listen() {
    let app = start("--deaf");
    click("1;3;7");
    thread::sleep(AFTER_A_TURN);
    end(app);
    assert_eq!(lines("tap ").len(), 2, "{:?}", notes());
    assert_eq!(lines("start ").len(), 2, "no second copy");
}

fn an_app_that_windows_starts() {
    let start = Instant::now();
    click("1;4;8");
    println!("tap_server: a start for a tap took {:?}", start.elapsed());
    // Still locked, so the newer one takes its place.
    thread::sleep(AFTER_A_TURN);
    click("1;6;2");
    let started = lines("start ").pop().expect("a start");
    let pid = started.strip_suffix(" for-a-tap");
    let pid = pid.and_then(|line| line.strip_prefix("start "));
    let pid = pid.unwrap_or_else(|| panic!("Windows starts the app: {started}"));
    wait_for(&format!("tap {pid} 6 2"));
    let taps = lines("tap ");
    assert_eq!(taps.len(), 3, "the newest alone: {taps:?}");
    assert_eq!(lines("start ").len(), 3, "one copy");
    fs::write(folder().join(format!("close-{pid}")), "").expect("a file");
    wait_for(&format!("end {pid}"));
}

fn two_copies() {
    let (first, second) = (start("--by-hand"), start("--by-hand"));
    click("1;8;1");
    wait_until("a tap in one of them", || lines("tap ").len() == 4);
    let of_first = format!("tap {} 8 1", first.id());
    let (told, other) = if lines("tap ").last() == Some(&of_first) {
        (first, second)
    } else {
        (second, first)
    };
    println!(
        "tap_server: of two copies the first is called: {}",
        told.id() < other.id()
    );
    end(told);
    click("1;9;1");
    wait_for(&format!("tap {} 9 1", other.id()));
    assert_eq!(lines("start ").len(), 5, "no other copy");

    // Calls that run as the app closes.
    let callers: Vec<_> = (0..4)
        .map(|_| {
            thread::spawn(|| {
                // SAFETY: as in `run`.
                unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                    .ok()
                    .expect("a use of COM");
                let activator = activator().expect("the app's class");
                let start = Instant::now();
                while call(&activator, "1;2;2").is_ok() {
                    assert!(start.elapsed() < MAX_STEP, "the app never closes");
                }
            })
        })
        .collect();
    thread::sleep(AFTER_A_TURN);
    end(other);
    for caller in callers {
        caller.join().expect("the calls end with the app");
    }
    // A caller that was late started a copy of its own.
    assert_eq!(lines("start ").len(), 5, "{:?}", notes());
}

fn no_process_stays() {
    for line in lines("start ") {
        let pid = line.split(' ').nth(1).expect("a number").to_owned();
        assert_eq!(lines(&format!("end {pid}")).len(), 1, "{line}");
        wait_until("its end", || {
            let filter = format!("PID eq {pid}");
            let listed = Command::new("tasklist")
                .args(["/NH", "/FI", &filter])
                .output();
            let listed = listed.expect("the list of processes").stdout;
            !String::from_utf8_lossy(&listed).contains("tap_server")
        });
    }
}
