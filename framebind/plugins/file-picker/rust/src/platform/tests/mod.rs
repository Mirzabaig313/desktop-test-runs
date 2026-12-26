//! The request reader and the reply writer against the vectors, the capped read, and the engine
//! over a fake picker, run by the driver as a host runs a half.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use framebind_core::plugin::{HalfCall, HalfReply, PluginError};

use super::{ErrorCode, PICK};

mod cancel;
mod engine;
mod reply;
mod request;

/// A hang guard only: every wait ends by the event it waits for.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// What a platform half answers with `code`.
fn answered(code: ErrorCode) -> PluginError {
    PluginError::Plugin {
        code: code.code(),
        message: code.message().to_owned(),
    }
}

/// A pick made by hand, offering any file, on the host's `flag` of its cancel; its answer arrives
/// on the receiver.
fn call_by_hand(
    id: u64,
    flag: &Arc<AtomicBool>,
) -> (HalfCall, Receiver<Result<Vec<u8>, PluginError>>) {
    let (answer_to, answer) = mpsc::channel();
    let reply = HalfReply::new(
        id,
        true,
        Arc::clone(flag),
        Arc::new(move |_, result| {
            let _ = answer_to.send(result);
        }),
    );
    let any_file = vec![1, 0, 0, 0, 0];
    (HalfCall::new(id, PICK, true, any_file, reply), answer)
}

#[test]
fn each_error_code_has_its_sentence() {
    // The Kotlin half's `FilePickerErrorCode` has the same numbers and sentences.
    let codes = [
        (ErrorCode::TooLarge, 1, "the file is over its cap"),
        (ErrorCode::Unreadable, 2, "the file could not be read"),
        (ErrorCode::BadType, 3, "a file type is refused"),
        (ErrorCode::Busy, 4, "a pick is already running"),
        (ErrorCode::Cancelled, 5, "the pick was cancelled"),
    ];
    for (code, number, message) in codes {
        assert_eq!((code.code(), code.message()), (number, message));
        assert_eq!(PluginError::from(code), answered(code));
    }
}
