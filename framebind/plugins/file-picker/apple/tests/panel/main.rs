//! The half over this Mac's real open panel, for a person. It opens a small window and eight file
//! panels, one after the other, and prints what to do with each and what the half answered. It
//! prints a file's type and size, never its name.
//!
//! ```sh
//! cargo test -p framebind-plugin-file-picker-apple --test panel -- --open
//! ```
//!
//! AppKit runs on the main thread only, so this binary has its own `main`. Without `--open` it does
//! nothing.

#[cfg(target_os = "macos")]
#[path = "../rect/mod.rs"]
mod rect;
#[cfg(target_os = "macos")]
mod window;

#[cfg(target_os = "macos")]
fn main() {
    if std::env::args().any(|argument| argument == "--open") {
        window::run_app(|| {
            std::thread::spawn(|| {
                let passed = steps::all();
                std::process::exit(i32::from(!passed));
            });
        });
    } else {
        println!("skipped: opens real file panels only with `-- --open`");
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("skipped: the open panel is the native Mac's");
}

#[cfg(target_os = "macos")]
mod steps {
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::time::Duration;

    use framebind_core::plugin::{PluginError, Reader, Writer};
    use framebind_plugin_file_picker::platform::PICK;
    use framebind_plugin_file_picker_apple::FilePickerHalf;
    use framebind_test::plugin::half::{CallTicket, HalfDriver};

    use super::window;

    /// How long a panel stays before the half closes it, for the person to see it.
    const SHOWN: Duration = Duration::from_secs(3);
    /// Long enough for a sheet's closing animation.
    const CLOSING: Duration = Duration::from_secs(2);

    /// What the person is asked to do, and the check of what came.
    type Step = (&'static str, fn(&HalfDriver) -> bool);

    pub fn all() -> bool {
        let driver = HalfDriver::new(Arc::new(FilePickerHalf::new()));
        let steps: [Step; 6] = [
            (
                "Two sheets, one after the other. DO: choose any small file in each. SEE: both \
                 come down from this window.",
                two_picks,
            ),
            (
                "A sheet for pictures only. DO: press Cancel. SEE: files that are no pictures \
                 are grey.",
                pictures,
            ),
            (
                "A sheet that closes itself. DO: nothing. SEE: it goes away after three seconds.",
                closed_by_a_cancel,
            ),
            (
                "A sheet that closes itself, and a second one at once. DO: nothing with the \
                 first; press Cancel in the second. SEE: the second comes down from this window.",
                pick_after_a_cancel,
            ),
            (
                "The window goes away. A panel of its own opens. DO: choose any small file.",
                modeless,
            ),
            (
                "A panel of its own that closes itself. DO: nothing. SEE: it goes away after \
                 three seconds.",
                modeless_closed_by_a_cancel,
            ),
        ];
        let mut passed = true;
        for (index, (text, step)) in steps.iter().enumerate() {
            println!("\nSTEP {} of {}. {text}", index + 1, steps.len());
            let is_right = step(&driver);
            println!(
                "   step {}: {}",
                index + 1,
                if is_right { "ok" } else { "WRONG" }
            );
            passed &= is_right;
        }
        println!("\npanel: {}", if passed { "passed" } else { "FAILED" });
        passed
    }

    fn two_picks(driver: &HalfDriver) -> bool {
        let first = answer_of(&driver.call(PICK, request(&[])));
        let second = answer_of(&driver.call(PICK, request(&[])));
        (first, second) == (Some(true), Some(true))
    }

    fn pictures(driver: &HalfDriver) -> bool {
        answer_of(&driver.call(PICK, request(&["image/*"]))) == Some(false)
    }

    fn closed_by_a_cancel(driver: &HalfDriver) -> bool {
        let is_shown = cancel_shown(driver, window::has_sheet);
        pause(CLOSING);
        report("the sheet is gone", !window::has_sheet()) && is_shown
    }

    fn pick_after_a_cancel(driver: &HalfDriver) -> bool {
        cancel_shown(driver, window::has_sheet);
        let second = driver.call(PICK, request(&[]));
        pause(CLOSING);
        let is_on_window = report("the second sheet is on the window", window::has_sheet());
        answer_of(&second) == Some(false) && is_on_window
    }

    fn modeless(driver: &HalfDriver) -> bool {
        window::hide();
        answer_of(&driver.call(PICK, request(&[]))) == Some(true)
    }

    fn modeless_closed_by_a_cancel(driver: &HalfDriver) -> bool {
        let is_shown = cancel_shown(driver, window::has_other_window);
        pause(CLOSING);
        report("the panel is gone", !window::has_other_window()) && is_shown
    }

    fn cancel_shown(driver: &HalfDriver, is_shown: fn() -> bool) -> bool {
        let ticket = driver.call(PICK, request(&[]));
        pause(SHOWN);
        let was_shown = report("it was shown", is_shown());
        driver.cancel(&ticket);
        driver.wait_for_hooks();
        driver.wait_for_calls();
        was_shown
    }

    fn report(what: &str, is_so: bool) -> bool {
        println!("   {what}: {}", if is_so { "yes" } else { "NO" });
        is_so
    }

    /// Whether a file came, or `None` for an error. It waits as long as the person takes.
    fn answer_of(ticket: &CallTicket) -> Option<bool> {
        let answer = loop {
            // `CallTicket::answer` stops after a time shorter than a person needs.
            if let Some(answer) = ticket.try_answer() {
                break answer;
            }
            pause(Duration::from_millis(100));
        };
        let file = answer.and_then(|reply| read(&reply));
        match &file {
            Ok(Some((mime_type, size))) => println!("   a file of type {mime_type}, {size} bytes"),
            Ok(None) => println!("   closed with no file"),
            Err(error) => println!("   {error:?}"),
        }
        file.ok().map(|file| file.is_some())
    }

    /// `None` for a closed picker.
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

    fn request(types: &[&str]) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(1);
        w.u32(u32::try_from(types.len()).expect("a few types"));
        for mime_type in types {
            w.str(mime_type);
        }
        w.finish()
    }

    fn pause(time: Duration) {
        let (_kept, never) = mpsc::channel::<()>();
        let _ = never.recv_timeout(time);
    }
}
