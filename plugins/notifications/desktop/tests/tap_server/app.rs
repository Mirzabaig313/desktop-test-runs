//! The app: a half as a host runs it, which writes down what it is told. It ends once the file
//! `close`, or the one with its own number, is there.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use framebind_core::plugin::{Reader, Writer};
use framebind_plugin_notifications::platform::{SHOW, TAPPED};
use framebind_plugin_notifications_desktop::NotificationsHalf;
use framebind_test::plugin::half::{EventLog, HalfDriver, SentEvent};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::HSTRING;

pub const APP_ID: &str = "Example.FramebindTapTest";

/// How long an app started for a tap stays locked: it listens after that.
const LOCKED: Duration = Duration::from_millis(1_500);

/// The app's own end, when nobody ends it.
const MAX_LIFE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// It posts, and listens at once.
    ByHand,
    /// It posts, and never listens.
    Deaf,
    /// Windows started it. It posts nothing, and listens after its unlock.
    StartedForATap,
}

/// The notes of all the copies, beside the program: one that Windows starts has another environment.
pub fn folder() -> PathBuf {
    let program = std::env::current_exe().expect("a program");
    program.with_file_name("framebind-tap-notes")
}

pub fn note(line: &str) {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder().join("notes.txt"));
    // In one write, so that the lines of two copies do not mix.
    let written = file.and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()));
    written.expect("a note");
}

pub fn run(kind: Kind) {
    let pid = std::process::id();
    let name = match kind {
        Kind::ByHand => "by-hand",
        Kind::Deaf => "deaf",
        Kind::StartedForATap => "for-a-tap",
    };
    note(&format!("start {pid} {name}"));
    let started = Instant::now();
    let driver = HalfDriver::new(Arc::new(NotificationsHalf::new()));
    // After the half, as a host can do it.
    // SAFETY: the id ends in a NUL and lives past the call.
    unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID)) }
        .expect("the process's app id");
    if kind != Kind::StartedForATap {
        let shown = driver.call(SHOW, show_message()).answer();
        assert_eq!(shown, Ok(vec![0]));
        note(&format!("posted {pid}"));
    }
    let own_end = folder().join(format!("close-{pid}"));
    let every_end = folder().join("close");
    let mut log: Option<EventLog> = None;
    while started.elapsed() < MAX_LIFE && !own_end.exists() && !every_end.exists() {
        let is_locked = kind == Kind::StartedForATap && started.elapsed() < LOCKED;
        if log.is_none() && kind != Kind::Deaf && !is_locked {
            note(&format!("listens {pid}"));
            log = Some(driver.listen());
        }
        for event in log.iter().flat_map(EventLog::take) {
            let (id, place) = read_tap(&event);
            note(&format!("tap {pid} {id} {place}"));
        }
        thread::sleep(Duration::from_millis(10));
    }
    let closing = Instant::now();
    driver.close();
    driver.wait_for_hooks();
    println!("tap_server: a close took {:?}", closing.elapsed());
    note(&format!("end {pid}"));
}

/// Ends every app that runs.
pub fn end_all() {
    fs::write(folder().join("close"), "").expect("a file");
}

/// A silent notification with the id 1, as the app's half writes it.
fn show_message() -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1).u32(1).str("default").none().u8(0);
    w.str("Tap test").none().u32(7).u8(0);
    w.finish()
}

fn read_tap(event: &SentEvent) -> (u32, u32) {
    assert_eq!(event.event, TAPPED);
    let mut r = Reader::new(&event.payload);
    assert_eq!(r.u8(), Ok(1));
    let tap = (r.u32().expect("an id"), r.u32().expect("a place"));
    r.finish().expect("the whole event");
    tap
}
