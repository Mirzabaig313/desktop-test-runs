//! The test seam of [`super`]: the page lock is process-global, so a test installs its own for
//! its thread only, and every lock, unlock and wipe is written to a log of the same thread.
//! Production code never reads this module's port: a test that installs the process's lock
//! (`install_page_lock`) does not change what any other test sees.

use std::cell::{Cell, RefCell};

use super::{PageLock, Port};

/// One call that a test asserts the order of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// The port was asked to lock a range.
    Lock { start: usize, len: usize },
    /// The port was asked to unlock a range.
    Unlock { start: usize, len: usize },
    /// A secret allocation was zeroed.
    Wipe { start: usize, len: usize },
}

thread_local! {
    static THIS_THREAD: Cell<Option<&'static Port>> = const { Cell::new(None) };
    static LOG: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// Per `SecretBlock::lock` call on this thread: the bytes the `String` already held.
    static LOCKED_TEXT_BYTES: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn port_of_this_thread() -> Option<&'static Port> {
    THIS_THREAD.with(Cell::get)
}

/// Puts the thread back to no port when it drops, for a test run on the main thread (with
/// `--test-threads=1`), where the next test would see the port of this one.
pub(crate) struct PortGuard;

impl Drop for PortGuard {
    fn drop(&mut self) {
        THIS_THREAD.with(|cell| cell.set(None));
    }
}

/// Makes `lock` this thread's page lock until the guard drops, with an empty log. The small
/// `Port` is leaked.
pub(crate) fn use_port(lock: &'static dyn PageLock) -> PortGuard {
    take_events();
    let port: &'static Port = Box::leak(Box::new(Port::new(lock)));
    THIS_THREAD.with(|cell| cell.set(Some(port)));
    PortGuard
}

/// Writes `event` to this thread's log.
pub(crate) fn record(event: Event) {
    LOG.with(|log| log.borrow_mut().push(event));
}

/// This thread's log, emptied.
pub(crate) fn take_events() -> Vec<Event> {
    LOG.with(|log| std::mem::take(&mut *log.borrow_mut()))
}

/// Writes down that `SecretBlock::lock` ran on a `String` holding `len` bytes. A lock taken
/// after the secret was copied in shows as a call with a length above zero.
pub(crate) fn note_lock_target(len: usize) {
    LOCKED_TEXT_BYTES.with(|calls| calls.borrow_mut().push(len));
}

/// The bytes each `SecretBlock::lock` call on this thread found already in its `String`, in call
/// order, emptied.
pub(crate) fn take_lock_targets() -> Vec<usize> {
    LOCKED_TEXT_BYTES.with(|calls| std::mem::take(&mut *calls.borrow_mut()))
}
