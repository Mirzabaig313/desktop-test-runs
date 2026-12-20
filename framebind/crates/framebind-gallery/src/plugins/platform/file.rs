//! The File card: "Pick" opens the system's document picker through the file picker plugin, and
//! the card shows the picked file's name, type, size and the 32-bit sum of its bytes, which the
//! phone check compares with the twin's direct read of the same file.
//!
//! The pick runs on a pool thread ([`spawn`]), where the sum is made and the picked file is
//! dropped, which wipes its bytes; only the name, the type and two numbers reach the UI thread.
//! A second tap cancels the pick before it, and leaving the page cancels the pick in flight.

use std::rc::Rc;

use framebind_core::{LiveRegion, View, signal, spawn};
use framebind_plugin_file_picker::{FilePicker, PickError, PickOptions, PickedFile};
use framebind_widgets::{SPACE, button, card, column};

use super::rebuilt;
use crate::card_header;
use crate::plugins::Calls;
use crate::plugins::result_line;

/// The card's line before a pick, and after a pick the user closed.
const NO_FILE: &str = "No file picked";
/// The file is over the plugin's cap.
const TOO_LARGE: &str = "File too large";
/// The file could not be read, or the plugin's reply was refused.
const UNREADABLE: &str = "File unreadable";
/// No half answers the plugin's channel on this platform or in this build.
const UNAVAILABLE: &str = "File picker unavailable";
/// A pick of the plugin is already running.
const BUSY: &str = "A pick is already running";
/// No pool thread took the pick, or the plugin's host went away.
const NOT_STARTED: &str = "The pick could not start";
/// The name of a file whose provider gives none, the twin's `PlatformModel.NO_NAME`.
const NO_NAME: &str = "(no name)";

/// What the card shows: a status line, or the picked file's lines.
enum FileShown {
    Status(&'static str),
    Read(FileLines),
}

/// What the card shows of a picked file. The name and the lines made from it are display text,
/// not wiped: the plugin's `PickedFile` wipes its own name and bytes when it drops.
struct FileLines {
    name: String,
    file_type: String,
    size: usize,
    sum: u32,
}

/// `sum` with every byte of `bytes` added as an unsigned value, wrapping at 2^32: the twin's
/// `PlatformModel.addToSum`, a plain loop, so a file read in parts sums as the whole.
pub(crate) fn add_to_sum(sum: u32, bytes: &[u8]) -> u32 {
    let mut total = sum;
    for &byte in bytes {
        total = total.wrapping_add(u32::from(byte));
    }
    total
}

/// The card. It sends nothing before the tap.
pub(crate) fn file_card() -> impl View {
    let shown = signal(FileShown::Status(NO_FILE));
    let calls = Calls::scoped();
    let picker = FilePicker::new();
    let pick = move || {
        let (token, number) = calls.start();
        let picker = picker.clone();
        let work = move || shown_after(picker.pick(&PickOptions::new(), &token));
        let calls = Rc::clone(&calls);
        let done = move |after: Option<FileShown>| {
            if let Some(after) = after
                && calls.is_newest(number)
            {
                shown.set(after);
            }
        };
        if !spawn(work, done) {
            shown.set(FileShown::Status(NOT_STARTED));
        }
    };
    card((
        card_header("File", "document picker"),
        button("Pick").on_tap(pick),
        rebuilt(move || Some(shown.with(file_lines))),
    ))
    .gap(SPACE.s)
}

/// What a pick's end shows; `None` for a pick a newer tap or the end of the page cancelled.
/// Runs on the pool thread: the file drops here.
fn shown_after(result: Result<Option<PickedFile>, PickError>) -> Option<FileShown> {
    let status = match result {
        Ok(Some(file)) => return Some(FileShown::Read(lines_of(&file))),
        Ok(None) => NO_FILE,
        Err(PickError::Cancelled) => return None,
        Err(PickError::TooLarge) => TOO_LARGE,
        Err(PickError::Unavailable) => UNAVAILABLE,
        Err(PickError::Busy) => BUSY,
        Err(PickError::Closed) => NOT_STARTED,
        // `Unreadable`, a type the plugin refused (the card asks for any type), and any error
        // `PickError` gains later.
        Err(_) => UNREADABLE,
    };
    Some(FileShown::Status(status))
}

/// The lines of a picked file: its name ([`NO_NAME`] when it has none), type, size and sum.
fn lines_of(file: &PickedFile) -> FileLines {
    let name = if file.name().is_empty() {
        NO_NAME
    } else {
        file.name()
    };
    FileLines {
        name: name.to_owned(),
        file_type: file.mime_type().to_owned(),
        size: file.bytes().len(),
        sum: add_to_sum(0, file.bytes()),
    }
}

/// The card's lines for `shown`.
fn file_lines(shown: &FileShown) -> Box<dyn View> {
    match shown {
        FileShown::Status(line) => {
            let line = *line;
            Box::new(result_line("File", LiveRegion::Polite, move || {
                line.to_owned()
            }))
        }
        FileShown::Read(file) => {
            let name = format!("Name: {}", file.name);
            let file_type = format!("Type: {}", file.file_type);
            let size = format!("Size: {} bytes", file.size);
            let sum = format!("Sum: {}", file.sum);
            Box::new(
                column((
                    result_line("Name", LiveRegion::Polite, move || name.clone()),
                    result_line("Type", LiveRegion::Off, move || file_type.clone()),
                    result_line("Size", LiveRegion::Off, move || size.clone()),
                    result_line("Sum", LiveRegion::Off, move || sum.clone()),
                ))
                .gap(SPACE.s),
            )
        }
    }
}
