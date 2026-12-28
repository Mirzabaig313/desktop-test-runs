//! Drops a caught panic's payload without a second unwind. Public for Framebind's own crates only.

#[cfg(test)]
mod tests;

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Drops a caught panic's payload. The payload's own `Drop` may panic too, which could abort the
/// process or unwind across a JNI export. That panic is caught, and its payload is leaked, because
/// dropping it may panic again.
pub fn drop_panic_payload(payload: Box<dyn Any + Send>) {
    if let Err(second) = catch_unwind(AssertUnwindSafe(move || drop(payload))) {
        std::mem::forget(second);
    }
}
