//! Test seam of [`super`]. The page lock is process-global, so each test thread has a port of its
//! own and a log of every lock, unlock and wipe.

use std::cell::{Cell, RefCell};

use super::{PageLock, Port};

/// A call whose order the tests check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Lock { start: usize, len: usize },
    Unlock { start: usize, len: usize },
    Wipe { start: usize, len: usize },
}

thread_local! {
    static THIS_THREAD: Cell<Option<&'static Port>> = const { Cell::new(None) };
    static LOG: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// The bytes the `String` already held, for each `SecretBlock::lock` call.
    static LOCKED_TEXT_BYTES: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn port_of_this_thread() -> Option<&'static Port> {
    THIS_THREAD.with(Cell::get)
}

/// Removes the thread's port on drop. With `--test-threads=1` the next test runs on the same
/// thread.
pub(crate) struct PortGuard;

impl Drop for PortGuard {
    fn drop(&mut self) {
        THIS_THREAD.with(|cell| cell.set(None));
    }
}

/// Makes `lock` this thread's page lock until the guard drops, and empties the log.
pub(crate) fn use_port(lock: &'static dyn PageLock) -> PortGuard {
    take_events();
    let port: &'static Port = Box::leak(Box::new(Port::new(lock)));
    THIS_THREAD.with(|cell| cell.set(Some(port)));
    PortGuard
}

pub(crate) fn record(event: Event) {
    LOG.with(|log| log.borrow_mut().push(event));
}

pub(crate) fn take_events() -> Vec<Event> {
    LOG.with(|log| std::mem::take(&mut *log.borrow_mut()))
}

/// A length above zero means that a secret was copied in before its lock was taken.
pub(crate) fn note_lock_target(len: usize) {
    LOCKED_TEXT_BYTES.with(|calls| calls.borrow_mut().push(len));
}

/// Returns and empties the lengths that [`note_lock_target`] recorded.
pub(crate) fn take_lock_targets() -> Vec<usize> {
    LOCKED_TEXT_BYTES.with(|calls| std::mem::take(&mut *calls.borrow_mut()))
}
