//! The Windows host's log sink (desktop spec §14.10): each line goes to standard error when the
//! process has one, so a console, `framebind run` and the check run read it, and to the debugger's
//! output (`OutputDebugStringW`) always, which a debugger or DebugView shows, also for a release
//! build linked for the `windows` subsystem, which has no standard error. No file is written.
//!
//! The lines are the host's fixed kinds and numbers (`docs/host-contract.md` §15). The panic hook
//! writes its `panic_at=` line here too ([`install_panic_hook`]).

use std::sync::Once;

use framebind_host::app_config::write_stderr_line;
use framebind_host::panic_hook::{PanicLine, install_in};

#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "OutputDebugStringW and std's handle of standard error"
)]
mod output;

#[cfg(test)]
mod tests;

/// The most UTF-16 units one call of `OutputDebugStringW` is given, its ending NUL included: a
/// longer line goes in several calls.
pub(crate) const MAX_DEBUG_CHUNK_UNITS: usize = 256;

/// Writes one line where the module docs say. No heap operation of its own.
pub(crate) fn write_line(line: &str) {
    let stderr = output::has_stderr().then_some(write_stderr_line);
    write_line_to(line, stderr, output::debug_output);
}

/// Writes `line` to `stderr` when there is one, and to `debug` in chunks ([`debug_chunks`]).
fn write_line_to(line: &str, stderr: Option<impl FnOnce(&str)>, debug: impl FnMut(&[u16])) {
    if let Some(stderr) = stderr {
        stderr(line);
    }
    debug_chunks(line, debug);
}

/// Hands `emit` `line` and a line feed as UTF-16, in chunks of at most [`MAX_DEBUG_CHUNK_UNITS`]
/// units, each ending in a NUL, as `OutputDebugStringW` takes them. A surrogate pair is never
/// split. No heap operation: the chunk is on the stack.
pub(crate) fn debug_chunks(line: &str, mut emit: impl FnMut(&[u16])) {
    let mut chunk = [0_u16; MAX_DEBUG_CHUNK_UNITS];
    let mut len = 0;
    for character in line.chars().chain(['\n']) {
        let mut pair = [0_u16; 2];
        let units = character.encode_utf16(&mut pair);
        // One place stays for the NUL.
        if len + units.len() >= MAX_DEBUG_CHUNK_UNITS {
            chunk[len] = 0;
            emit(&chunk[..=len]);
            len = 0;
        }
        chunk[len..len + units.len()].copy_from_slice(units);
        len += units.len();
    }
    chunk[len] = 0;
    emit(&chunk[..=len]);
}

/// The panic hook's sink: the `panic_at=` line, written as every other line is. It allocates
/// nothing and takes no lock of the host's.
#[cfg_attr(test, expect(dead_code, reason = "the tests set no panic hook"))]
fn panic_sink(line: &PanicLine) {
    write_line(panic_text(line));
}

/// The text of a panic line. The line is ASCII (`PanicLine`), so the fixed line stands in for a
/// state that cannot be reached.
fn panic_text(line: &PanicLine) -> &str {
    line.as_c_str().to_str().unwrap_or(UNKNOWN_PANIC_LINE)
}

/// The panic line of a location that is not text.
const UNKNOWN_PANIC_LINE: &str = "panic_at=unknown";

/// Sets the host's panic hook once per process, with [`write_line`] as its sink. The host's
/// tests set none, since it would hide a failing test's message.
#[cfg_attr(test, expect(dead_code, reason = "the tests set no panic hook"))]
pub(crate) fn install_panic_hook() {
    static INSTALLED: Once = Once::new();
    install_in(&INSTALLED, panic_sink);
}

/// Whether std's raw handle of standard error is one: a program of the `windows` subsystem
/// started with none has a null one, and a failed lookup gives `INVALID_HANDLE_VALUE` (-1).
pub(crate) fn is_handle(raw: isize) -> bool {
    raw != 0 && raw != -1
}

/// Every line goes to standard error on a target with no Windows (the tests).
#[cfg(not(target_os = "windows"))]
mod output {
    pub(super) fn has_stderr() -> bool {
        true
    }

    pub(super) fn debug_output(_units: &[u16]) {}
}
