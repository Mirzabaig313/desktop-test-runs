//! The File card: picks a file and shows its name, type, size and the sum of its bytes.
//!
//! The pool thread that picks the file also sums and drops it, which wipes its bytes. Only the
//! lines on the card reach the UI thread.

use framebind_core::plugin::CancelToken;
use framebind_core::{LiveRegion, View, signal};
use framebind_plugin_file_picker::{FilePicker, PickError, PickOptions, PickedFile};
use framebind_widgets::{SPACE, button, card, column, text};

use super::rebuilt;
use crate::card_header;
use crate::plugins::Calls;

/// Before a pick, and after one that the user closed.
const NO_FILE: &str = "No file picked";
const TOO_LARGE: &str = "File too large";
/// The file could not be read, or the plugin refused the reply.
const UNREADABLE: &str = "File unreadable";
/// Nothing answers the plugin's channel in this build.
const UNAVAILABLE: &str = "File picker unavailable";
const BUSY: &str = "A pick is already running";
/// No pool thread took the pick, or the plugin's host is gone.
const NOT_STARTED: &str = "The pick could not start";
/// For a file whose provider gives no name.
const NO_NAME: &str = "(no name)";

enum FileShown {
    Status(&'static str),
    Read(FileLines),
}

/// Display text, which is not wiped. `PickedFile` wipes its own name and bytes.
struct FileLines {
    name: String,
    file_type: String,
    size: usize,
    sum: u32,
}

/// Adds every byte to `sum`, wrapping at 2^32, so a file read in parts sums as the whole.
pub(crate) fn add_to_sum(sum: u32, bytes: &[u8]) -> u32 {
    let mut total = sum;
    for &byte in bytes {
        total = total.wrapping_add(u32::from(byte));
    }
    total
}

pub(crate) fn file_card() -> impl View {
    let shown = signal(FileShown::Status(NO_FILE));
    let calls = Calls::scoped();
    let picker = FilePicker::new();
    let pick = move || {
        let picker = picker.clone();
        let work = move |token: CancelToken| shown_after(picker.pick(&PickOptions::new(), &token));
        let done = move |after: Option<FileShown>| {
            if let Some(after) = after {
                shown.set(after);
            }
        };
        if !calls.spawn_newest(work, done) {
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

/// What to show when a pick ends, or `None` if it was cancelled. Runs on the pool thread, where the
/// file is dropped.
fn shown_after(result: Result<Option<PickedFile>, PickError>) -> Option<FileShown> {
    let status = match result {
        Ok(Some(file)) => return Some(FileShown::Read(lines_of(&file))),
        Ok(None) => NO_FILE,
        Err(PickError::Cancelled) => return None,
        Err(PickError::TooLarge) => TOO_LARGE,
        Err(PickError::Unavailable) => UNAVAILABLE,
        Err(PickError::Busy) => BUSY,
        Err(PickError::Closed) => NOT_STARTED,
        // `Unreadable`, or an error added later.
        Err(_) => UNREADABLE,
    };
    Some(FileShown::Status(status))
}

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

fn file_lines(shown: &FileShown) -> Box<dyn View> {
    match shown {
        FileShown::Status(line) => {
            let line = *line;
            Box::new(
                text(move || line.to_owned())
                    .name("File")
                    .live(LiveRegion::Polite),
            )
        }
        FileShown::Read(file) => {
            let name = format!("Name: {}", file.name);
            let file_type = format!("Type: {}", file.file_type);
            let size = format!("Size: {} bytes", file.size);
            let sum = format!("Sum: {}", file.sum);
            Box::new(
                column((
                    text(move || name.clone())
                        .name("Name")
                        .live(LiveRegion::Polite),
                    text(move || file_type.clone()).name("Type"),
                    text(move || size.clone()).name("Size"),
                    text(move || sum.clone()).name("Sum"),
                ))
                .gap(SPACE.s),
            )
        }
    }
}
