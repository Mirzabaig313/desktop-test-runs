use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

mod fake;
mod half;
mod logging;
mod reading;
mod source;

/// Only stops a hung test.
const LONG: Duration = Duration::from_secs(10);

/// A panic of another test thread does not hide this one's result.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
