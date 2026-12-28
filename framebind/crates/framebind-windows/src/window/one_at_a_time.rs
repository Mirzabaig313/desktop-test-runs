//! Keeps the machine tests to one real window at a time. Windows gives the keyboard focus to one
//! window, and tests run in parallel. Hold the lock from before the window is made until it is
//! gone.

use std::sync::{Mutex, MutexGuard, PoisonError};

static REAL_WINDOWS: Mutex<()> = Mutex::new(());

/// A test that panicked leaves nothing to undo, so a poisoned lock is fine.
#[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "taken by the Windows machine tests")
)]
pub(crate) fn real_window() -> MutexGuard<'static, ()> {
    REAL_WINDOWS.lock().unwrap_or_else(PoisonError::into_inner)
}
