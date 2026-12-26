//! The log sink: Rust's lines go to the C callback the shell passed to `framebind_host_create`,
//! which writes them with its own logger. Lines are fixed words and numbers only
//! (`docs/host-contract.md` §15).
//!
//! The host's log closures capture the callback, so each host has its own. Two places have no
//! host to take it from: the export guard (a panic is caught before any handle is looked up) and
//! the panic hook, whose sink is a plain `fn`. They read a process-wide copy, set by the create
//! export; the last host created sets it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_host::host::Log;
use framebind_host::panic_hook::PanicLine;

use crate::codes::{LOG_ERROR, LOG_INFO};

/// The shell's log callback, as C declares it (`framebind_log_fn`). Rust takes it as an
/// `Option<LogFn>`: a null callback from C is `None`, and a null function pointer typed as
/// `LogFn` would be undefined behaviour.
pub(crate) type LogFn = extern "C" fn(level: i32, utf8: *const u8, len: usize);

/// The callback the guard and the panic hook use. A `Mutex` over a `Copy` value: the hook runs
/// inside a panic and allocates nothing, and the lock is held only to copy the pointer out.
static PROCESS_SINK: Mutex<Option<LogFn>> = Mutex::new(None);

/// The sink's lock. A poisoned one is taken as it is: only a copy of a function pointer runs
/// under it, which cannot unwind.
fn process_sink() -> MutexGuard<'static, Option<LogFn>> {
    PROCESS_SINK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sets the process-wide callback, or clears it with `None`.
pub(crate) fn set_process_sink(sink: Option<LogFn>) {
    *process_sink() = sink;
}

/// Makes `sink` the process-wide callback when there is one; a null callback leaves the earlier
/// one, so a host made without a log does not silence the panic lines of a host that has one.
pub(crate) fn adopt_process_sink(sink: Option<LogFn>) {
    if sink.is_some() {
        set_process_sink(sink);
    }
}

/// The process-wide callback now, for a test that puts it back.
#[cfg(test)]
pub(crate) fn process_sink_now() -> Option<LogFn> {
    *process_sink()
}

/// Passes `line` to `sink` at `level`; a missing sink drops it.
pub(crate) fn emit(sink: Option<LogFn>, level: i32, line: &str) {
    if let Some(sink) = sink {
        sink(level, line.as_ptr(), line.len());
    }
}

/// A host's log for lines of facts (`fonts=1`, `metal=apple9`).
pub(crate) fn info_log(sink: Option<LogFn>) -> Log {
    Arc::new(move |line| emit(sink, LOG_INFO, line))
}

/// A host's log for failure kinds (`render_error=...`, `font_error=...`).
pub(crate) fn error_log(sink: Option<LogFn>) -> Log {
    Arc::new(move |line| emit(sink, LOG_ERROR, line))
}

/// Logs a failure kind to the process-wide callback.
pub(crate) fn process_error(line: &str) {
    let sink = *process_sink();
    emit(sink, LOG_ERROR, line);
}

/// Passes a panic's location line to `sink` as an error. It reads the line's bytes and
/// allocates nothing, as the hook that calls it must not.
pub(crate) fn write_panic_line(sink: Option<LogFn>, line: &PanicLine) {
    if let Some(sink) = sink {
        let bytes = line.as_c_str().to_bytes();
        sink(LOG_ERROR, bytes.as_ptr(), bytes.len());
    }
}

/// The panic hook's sink: the location line goes to the process-wide callback.
pub(crate) fn panic_sink(line: &PanicLine) {
    let sink = *process_sink();
    write_panic_line(sink, line);
}

#[cfg(test)]
mod tests;
