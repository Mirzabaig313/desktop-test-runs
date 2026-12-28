//! Where log lines go: to standard error, if the process has one, and always to the debugger's
//! output. A release build for the `windows` subsystem has no standard error, but a debugger or
//! DebugView shows its lines.

use std::sync::Once;

use framebind_host::app_config::write_stderr_line;
use framebind_host::panic_hook::{PanicLine, install_in};

#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "OutputDebugStringW")]
mod output;

#[cfg(test)]
mod tests;

/// Most UTF-16 units for one call of `OutputDebugStringW`, with the NUL. A longer line takes
/// several calls.
pub(crate) const MAX_DEBUG_CHUNK_UNITS: usize = 256;

/// Makes no heap operation, since the panic hook uses it too.
pub(crate) fn write_line(line: &str) {
    let stderr = output::has_stderr().then_some(write_stderr_line);
    write_line_to(line, stderr, output::debug_output);
}

fn write_line_to(line: &str, stderr: Option<impl FnOnce(&str)>, debug: impl FnMut(&[u16])) {
    if let Some(stderr) = stderr {
        stderr(line);
    }
    debug_chunks(line, debug);
}

/// Hands `line` and a line feed to `emit` as UTF-16 chunks that end in a NUL. Never splits a
/// surrogate pair.
pub(crate) fn debug_chunks(line: &str, mut emit: impl FnMut(&[u16])) {
    let mut chunk = [0_u16; MAX_DEBUG_CHUNK_UNITS];
    let mut len = 0;
    for character in line.chars().chain(['\n']) {
        let mut pair = [0_u16; 2];
        let units = character.encode_utf16(&mut pair);
        // One unit stays free for the NUL.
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

/// Allocates nothing and takes no lock.
#[cfg_attr(test, expect(dead_code, reason = "the tests set no panic hook"))]
fn panic_sink(line: &PanicLine) {
    write_line(panic_text(line));
}

/// The line is always ASCII, so the fallback is never used.
fn panic_text(line: &PanicLine) -> &str {
    line.as_c_str().to_str().unwrap_or(UNKNOWN_PANIC_LINE)
}

const UNKNOWN_PANIC_LINE: &str = "panic_at=unknown";

/// Sets the panic hook once per process.
#[cfg_attr(test, expect(dead_code, reason = "the tests set no panic hook"))]
pub(crate) fn install_panic_hook() {
    static INSTALLED: Once = Once::new();
    install_in(&INSTALLED, panic_sink);
}

/// A program of the `windows` subsystem has a null handle, and a failed lookup gives
/// `INVALID_HANDLE_VALUE` (-1).
pub(crate) fn is_handle(raw: isize) -> bool {
    raw != 0 && raw != -1
}

#[cfg(not(target_os = "windows"))]
mod output {
    pub(super) fn has_stderr() -> bool {
        true
    }

    pub(super) fn debug_output(_units: &[u16]) {}
}
