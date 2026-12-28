//! Caught panics of user code. The first of several goes on. The others are dropped with
//! [`drop_panic_payload`](framebind_text::unwind::drop_panic_payload), because a payload's own
//! `Drop` can panic.

use std::any::Any;

pub(crate) use framebind_text::unwind::drop_panic_payload;

pub(crate) type PanicPayload = Box<dyn Any + Send>;

/// Keeps `panic` if it is the first, and drops it otherwise.
pub(crate) fn keep_first_panic(first: &mut Option<PanicPayload>, panic: PanicPayload) {
    match first {
        None => *first = Some(panic),
        Some(_) => drop_panic_payload(panic),
    }
}
