//! Dropping a caught panic's payload without a second unwind.
//!
//! Every framework thread entry, JNI export and loop that runs code it does not own (an app's
//! handler, a host's hook, a plugin's side) catches that code's panics, and drops a payload it
//! does not re-raise through [`drop_panic_payload`]. The framework crates above this one
//! (`framebind-core`, `framebind-android`) use it from here, as they use [`crate::hash`].
//!
//! For the framework's own crates only, and hidden from the docs: it is public because those
//! crates reach it across a crate boundary, and Rust has no visibility for "these crates
//! only". It lives here because this is the lowest crate with such a site (the font worker).
//! An app does not need it and is not meant to call it.

#[cfg(test)]
mod tests;

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Drops a caught panic's payload, whose own `Drop` may panic too: that panic is caught, and
/// its payload is leaked rather than dropped, since its `Drop` may panic in turn.
///
/// The leak is bounded: at most one payload per payload dropped here, and only when that
/// payload's own `Drop` panics. Without this, such a payload would unwind out of the code that
/// dropped it: out of a thread's entry (whose panic, left in the thread's result, aborts the
/// process when the result drops), out of a loop mid-way, or across a JNI export.
pub fn drop_panic_payload(payload: Box<dyn Any + Send>) {
    if let Err(second) = catch_unwind(AssertUnwindSafe(move || drop(payload))) {
        std::mem::forget(second);
    }
}
