//! Catches panics in callbacks from the OS. A panic that reaches the end of an `extern "C"` or
//! `extern "system"` function aborts the process.

use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_text::unwind::drop_panic_payload;

/// Runs `body`. If it panics, logs `panic=<entry>` to `errors` and returns `fallback`. The panic's
/// message is never logged, since it can quote user data.
///
/// `entry` is a fixed name for the callback. To react to a panic, return `Some` from `body` and
/// pass `None` as the fallback.
pub fn guard_callback<T>(
    errors: &dyn Fn(&str),
    entry: &'static str,
    fallback: T,
    body: impl FnOnce() -> T,
) -> T {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|payload| {
        drop_panic_payload(payload);
        errors(&format!("panic={entry}"));
        fallback
    })
}

#[cfg(test)]
mod tests;
