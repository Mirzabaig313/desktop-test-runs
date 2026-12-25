//! What the buttons do, each on a thread of its own, so the main thread stays UIKit's.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{PluginError, Reader, Writer};
use framebind_plugin_file_picker::platform::PICK;
use framebind_plugin_file_picker_apple::FilePickerHalf;
use framebind_test::plugin::half::{CallTicket, HalfDriver};

/// How long a picker shows before a button's own cancel.
const SHOWN: Duration = Duration::from_secs(3);
/// Inside the sheet's opening motion.
const OPENING: Duration = Duration::from_millis(150);

static DRIVER: LazyLock<HalfDriver> =
    LazyLock::new(|| HalfDriver::new(Arc::new(FilePickerHalf::new())));
/// The newest pick, for the button that cancels it.
static NEWEST: Mutex<Option<Arc<Pick>>> = Mutex::new(None);
static NUMBER: AtomicUsize = AtomicUsize::new(1);

/// A button's title, and what it does.
pub const BUTTONS: [(&str, fn()); 6] = [
    ("1  Pick any file", || drop(pick(&[]))),
    ("2  Pick a picture or a PDF", || {
        drop(pick(&["image/*", "application/pdf"]));
    }),
    ("3  Pick, cancel while it opens, pick again", || {
        cancel_after(OPENING);
        drop(pick(&[]));
    }),
    ("4  Pick, cancel after 3 s, pick again", || {
        cancel_after(SHOWN);
        drop(pick(&[]));
    }),
    ("5  Pick, cancel after 3 s", || cancel_after(SHOWN)),
    ("6  Cancel the pick that runs", cancel_newest),
];

/// Runs button number `index`.
pub fn press(index: usize) {
    if let Some((_, work)) = BUTTONS.get(index) {
        thread::spawn(work);
    }
}

struct Pick {
    number: usize,
    ticket: Mutex<CallTicket>,
    is_cancelled: AtomicBool,
}

/// Asks for a file, and prints the answer when it comes.
fn pick(types: &[&str]) -> Arc<Pick> {
    let mut w = Writer::new();
    w.u8(1);
    w.u32(u32::try_from(types.len()).expect("a few types"));
    for mime_type in types {
        w.str(mime_type);
    }
    let pick = Arc::new(Pick {
        number: NUMBER.fetch_add(1, Ordering::Relaxed),
        ticket: Mutex::new(DRIVER.call(PICK, w.finish())),
        is_cancelled: AtomicBool::new(false),
    });
    println!("pick {}: asked", pick.number);
    *NEWEST.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&pick));
    let waits = Arc::clone(&pick);
    thread::spawn(move || waits.print_answer());
    pick
}

fn cancel_after(time: Duration) {
    let pick = pick(&[]);
    pause(time);
    pick.cancel();
}

fn cancel_newest() {
    let newest = NEWEST.lock().unwrap_or_else(PoisonError::into_inner).take();
    match newest {
        Some(pick) => pick.cancel(),
        None => println!("no pick to cancel"),
    }
}

impl Pick {
    fn cancel(&self) {
        let ticket = self.ticket.lock().unwrap_or_else(PoisonError::into_inner);
        self.is_cancelled.store(true, Ordering::SeqCst);
        DRIVER.cancel(&ticket);
        println!("pick {}: cancel sent", self.number);
    }

    /// Looks for the answer until it comes or the pick is cancelled, which answers nothing.
    fn print_answer(&self) {
        loop {
            let ticket = self.ticket.lock().unwrap_or_else(PoisonError::into_inner);
            let answer = ticket.try_answer();
            drop(ticket);
            if let Some(answer) = answer {
                println!("pick {}: {}", self.number, text_of(answer));
                return;
            }
            if self.is_cancelled.load(Ordering::SeqCst) {
                return;
            }
            pause(Duration::from_millis(100));
        }
    }
}

/// What an answer says, with no name and no byte of the file.
fn text_of(answer: Result<Vec<u8>, PluginError>) -> String {
    match answer.and_then(|reply| read(&reply)) {
        Ok(Some((mime_type, size))) => format!("a file of type {mime_type}, {size} bytes"),
        Ok(None) => "closed with no file".to_owned(),
        Err(PluginError::Plugin { code, message }) => format!("code {code}: {message}"),
        Err(error) => format!("{error:?}"),
    }
}

/// The type and the size a reply carries; `None` for a closed picker.
fn read(reply: &[u8]) -> Result<Option<(String, usize)>, PluginError> {
    let bad = |_| PluginError::BadMessage;
    let mut r = Reader::new(reply);
    r.u8().map_err(bad)?;
    if r.u8().map_err(bad)? == 0 {
        return Ok(None);
    }
    r.str().map_err(bad)?;
    let mime_type = r.str().map_err(bad)?.to_owned();
    r.u32().map_err(bad)?;
    Ok(Some((mime_type, r.bytes().map_err(bad)?.len())))
}

/// Time for a person, on this thread only.
fn pause(time: Duration) {
    let (_kept, never) = mpsc::channel::<()>();
    let _ = never.recv_timeout(time);
}
