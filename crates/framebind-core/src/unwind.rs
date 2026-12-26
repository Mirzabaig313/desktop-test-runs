//! Caught panics of user code: of several caught in one call, the first goes on (AGENTS.md
//! guideline 56), and every other payload is dropped through
//! [`drop_panic_payload`](framebind_text::unwind::drop_panic_payload), so a payload whose `Drop`
//! panics never unwinds out of the code that caught it.

use std::any::Any;

pub(crate) use framebind_text::unwind::drop_panic_payload;

/// A caught panic's payload.
pub(crate) type PanicPayload = Box<dyn Any + Send>;

/// Keeps `panic` in `first` when no panic is kept there yet; otherwise drops its payload with
/// [`drop_panic_payload`].
pub(crate) fn keep_first_panic(first: &mut Option<PanicPayload>, panic: PanicPayload) {
    match first {
        None => *first = Some(panic),
        Some(_) => drop_panic_payload(panic),
    }
}
