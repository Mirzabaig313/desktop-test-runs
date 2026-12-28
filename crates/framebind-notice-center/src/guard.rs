//! Panics that go no further.

use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_text::unwind::drop_panic_payload;

/// Runs `body`, the code of a block or of the delegate, catching a panic so it never unwinds into
/// the platform's frames (guideline 53); `None` after a panic.
pub(crate) fn guarded<T>(body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}
