use std::os::windows::io::AsRawHandle;

use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::core::PCWSTR;

use super::is_handle;

pub(super) fn has_stderr() -> bool {
    is_handle(
        std::io::stderr()
            .as_raw_handle()
            .expose_provenance()
            .cast_signed(),
    )
}

/// Takes one chunk of [`super::debug_chunks`].
pub(super) fn debug_output(units: &[u16]) {
    debug_assert_eq!(units.last(), Some(&0), "a chunk ends in a NUL");
    // SAFETY: `units` ends in a NUL and outlives the call, which only reads it.
    unsafe { OutputDebugStringW(PCWSTR(units.as_ptr())) };
}
