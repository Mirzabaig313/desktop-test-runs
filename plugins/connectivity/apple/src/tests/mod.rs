//! The half with a fake path monitor, under the driver that runs a half as a host does; and the
//! mapping of a path's values, the half's constants and the crate's no-logging scan.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

mod fake;
mod half;
mod logging;
mod reading;
mod source;

/// A hang guard only: every wait ends by the event it waits for.
const LONG: Duration = Duration::from_secs(10);

/// Locks a test's mutex; a panic of another test thread does not hide this one's result.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
