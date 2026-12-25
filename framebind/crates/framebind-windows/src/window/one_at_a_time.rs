//! One real window at a time in the test process, for the machine tests. Windows gives the front
//! and the keyboard's focus to one window, and tests run in parallel: a test that sends real
//! input, or waits for its window to show, holds this lock from before its window is made until
//! after it is gone, and so does every other test that makes a real window. Built for tests only.

use std::sync::{Mutex, MutexGuard, PoisonError};

static REAL_WINDOWS: Mutex<()> = Mutex::new(());

/// Waits until no other test has a real window. A test that panicked with the lock held left
/// nothing to undo, so a poisoned lock is taken as it is.
#[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "taken by the Windows machine tests")
)]
pub(crate) fn real_window() -> MutexGuard<'static, ()> {
    REAL_WINDOWS.lock().unwrap_or_else(PoisonError::into_inner)
}
