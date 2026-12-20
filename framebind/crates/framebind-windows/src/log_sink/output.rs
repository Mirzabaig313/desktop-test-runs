//! The two calls of the log sink on Windows.

use std::os::windows::io::AsRawHandle;

use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::core::PCWSTR;

use super::is_handle;

/// Whether the process has a standard error to write to.
pub(super) fn has_stderr() -> bool {
    is_handle(
        std::io::stderr()
            .as_raw_handle()
            .expose_provenance()
            .cast_signed(),
    )
}

/// Hands one chunk of [`super::debug_chunks`] to the debugger's output.
pub(super) fn debug_output(units: &[u16]) {
    debug_assert_eq!(units.last(), Some(&0), "a chunk ends in a NUL");
    // SAFETY: `units` ends in a NUL (`debug_chunks` writes one after every chunk), so Windows reads
    // within it, and it lives through the call. Windows only reads it.
    unsafe { OutputDebugStringW(PCWSTR(units.as_ptr())) };
}
