//! The log. Lines of fixed words and numbers go to the C callback of `framebind_host_create`.
//!
//! Each host's log closures hold its own callback. The panic hook and the export guard know no
//! host, so they use a copy for the process, that of the last host created with a callback.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_host::host::Log;
use framebind_host::panic_hook::PanicLine;

use crate::codes::{LOG_ERROR, LOG_INFO};

/// `framebind_log_fn` in the header. Taken as an `Option`, since C may pass null and a null `LogFn`
/// would be undefined behaviour.
pub(crate) type LogFn = extern "C" fn(level: i32, utf8: *const u8, len: usize);

/// The process's callback. The panic hook reads it, so the lock is held only to copy the pointer.
static PROCESS_SINK: Mutex<Option<LogFn>> = Mutex::new(None);

/// Nothing under the lock can unwind, so a poisoned one is usable.
fn process_sink() -> MutexGuard<'static, Option<LogFn>> {
    PROCESS_SINK.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn set_process_sink(sink: Option<LogFn>) {
    *process_sink() = sink;
}

/// A null callback leaves the earlier one, so that a host made without a log does not silence the
/// panic lines of another.
pub(crate) fn adopt_process_sink(sink: Option<LogFn>) {
    if sink.is_some() {
        set_process_sink(sink);
    }
}

#[cfg(test)]
pub(crate) fn process_sink_now() -> Option<LogFn> {
    *process_sink()
}

pub(crate) fn emit(sink: Option<LogFn>, level: i32, line: &str) {
    if let Some(sink) = sink {
        sink(level, line.as_ptr(), line.len());
    }
}

/// A host's log for facts, such as `fonts=1`.
pub(crate) fn info_log(sink: Option<LogFn>) -> Log {
    Arc::new(move |line| emit(sink, LOG_INFO, line))
}

/// A host's log for failures, such as `render_error=...`.
pub(crate) fn error_log(sink: Option<LogFn>) -> Log {
    Arc::new(move |line| emit(sink, LOG_ERROR, line))
}

/// Logs a failure to the process's callback.
pub(crate) fn process_error(line: &str) {
    let sink = *process_sink();
    emit(sink, LOG_ERROR, line);
}

/// Allocates nothing, since the panic hook calls it.
pub(crate) fn write_panic_line(sink: Option<LogFn>, line: &PanicLine) {
    if let Some(sink) = sink {
        let bytes = line.as_c_str().to_bytes();
        sink(LOG_ERROR, bytes.as_ptr(), bytes.len());
    }
}

pub(crate) fn panic_sink(line: &PanicLine) {
    let sink = *process_sink();
    write_panic_line(sink, line);
}

#[cfg(test)]
mod tests;
