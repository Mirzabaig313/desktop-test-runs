//! The guard a desktop host runs every callback from the OS inside, so no unwind crosses into
//! the platform (`docs/host-contract.md` §14, duty 7). A panic that unwinds to the end of an
//! `extern "C"` or `extern "system"` function aborts the process, so the window procedure, each
//! COM method, each dispatch closure of the event loop and each D-Bus handler runs its body
//! through [`guard_callback`] (desktop spec §14.9). Android's `guarded`
//! (`framebind-android/src/lib.rs`) and the Apple exports' (`framebind-apple/src/ffi/mod.rs`)
//! do the same for JNI and for the C functions.

use std::panic::{AssertUnwindSafe, catch_unwind};

use framebind_text::unwind::drop_panic_payload;

/// Runs `body` and returns its answer, or, when it panics, `fallback`, after one fixed
/// `panic=<entry>` line on `errors`. The line names the entry only, never the panic's message,
/// which can quote user data (rule 7). The payload is dropped first, with
/// [`drop_panic_payload`], so one whose own `Drop` panics is leaked instead of unwinding out of
/// here (guideline 53).
///
/// `entry` is a fixed name for the callback (`wnd_proc`, `dispatch`, `dbus`, an interface's
/// name). A caller that must act on the panic, such as closing the window whose state the
/// panic left untrusted, gives a fallback its body never returns: `None` around a body that
/// returns `Some`. Without a panic nothing is logged and nothing is allocated.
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
