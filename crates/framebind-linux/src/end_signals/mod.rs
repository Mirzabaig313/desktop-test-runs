//! Turns `SIGTERM` and `SIGINT` into a normal close of the window, so the app is masked and wiped
//! and its plugins are closed.
//!
//! The handler only sets a flag and writes to the loop's wake `eventfd`. It runs once
//! (`SA_RESETHAND`): a second signal of the same kind ends the process, even if the close hangs. A
//! signal that the parent process ignores (`nohup`) stays ignored.
//!
//! `rustix` has no public `sigaction`, so it is declared here in glibc's layout for x86_64 and
//! aarch64. The tests check it against the headers.

use std::ffi::{c_int, c_void};
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

#[cfg(test)]
mod tests;

const SIGINT: c_int = 2;
const SIGTERM: c_int = 15;
const SIGNALS: [c_int; 2] = [SIGINT, SIGTERM];

/// Resets the action to the default when the handler is entered.
const SA_RESETHAND: c_int = c_int::MIN;
/// Restarts an interrupted system call.
const SA_RESTART: c_int = 0x1000_0000;

const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;

const NO_FD: i32 = -1;

/// glibc's `struct sigaction` (`bits/sigaction.h`). glibc sets the restorer itself.
#[repr(C)]
#[derive(Clone, Copy)]
struct SigAction {
    handler: usize,
    mask: [u64; 16],
    flags: c_int,
    restorer: usize,
}

impl SigAction {
    const fn of(handler: usize, flags: c_int) -> SigAction {
        SigAction {
            handler,
            mask: [0; 16],
            flags,
            restorer: 0,
        }
    }
}

unsafe extern "C" {
    fn sigaction(signal: c_int, new: *const SigAction, old: *mut SigAction) -> c_int;
    fn write(fd: c_int, bytes: *const c_void, count: usize) -> isize;
    /// Where glibc keeps the calling thread's `errno`.
    fn __errno_location() -> *mut c_int;
}

/// Set by the handler, cleared by the loop.
static ASKED: AtomicBool = AtomicBool::new(false);
/// The loop's wake `eventfd`, or [`NO_FD`].
static WAKE: AtomicI32 = AtomicI32::new(NO_FD);

/// The signal handler. Can run on any thread.
extern "C" fn end_asked(_: c_int) {
    ASKED.store(true, Ordering::Release);
    let wake = WAKE.load(Ordering::Acquire);
    if wake == NO_FD {
        return;
    }
    let one = 1u64.to_ne_bytes();
    // SAFETY: `write` and `__errno_location` are async-signal-safe, and `one` outlives the call.
    // `errno` is restored for the interrupted code. If the descriptor is closed or full the write
    // only fails, and the flag is set anyway.
    unsafe {
        let errno = __errno_location();
        let before = *errno;
        write(wake, one.as_ptr().cast(), one.len());
        *errno = before;
    }
}

fn action_of(signal: c_int) -> Option<SigAction> {
    let mut now = SigAction::of(SIG_DFL, 0);
    // SAFETY: no new action is given, and the call writes only to `now`, which has the C type's
    // layout.
    let read = unsafe { sigaction(signal, std::ptr::null(), &raw mut now) };
    (read == 0).then_some(now)
}

/// False if the kernel refuses.
fn set_action(signal: c_int, action: &SigAction) -> bool {
    // SAFETY: `action` has the C type's layout and outlives the call. Its handler is `SIG_DFL` or
    // `end_asked`, which has the right signature and is async-signal-safe.
    unsafe { sigaction(signal, action, std::ptr::null_mut()) == 0 }
}

/// Holds the two signals while it lives. There must be only one in a process.
pub(crate) struct EndSignals {
    /// Keeps the descriptor open for the handler.
    _wake: Arc<OwnedFd>,
    taken: [bool; SIGNALS.len()],
}

impl EndSignals {
    /// Takes the signals over. Each wakes the loop through `wake`.
    pub(crate) fn take(wake: Arc<OwnedFd>) -> EndSignals {
        ASKED.store(false, Ordering::Release);
        WAKE.store(wake.as_raw_fd(), Ordering::Release);
        let handler = end_asked as extern "C" fn(c_int) as usize;
        let ours = SigAction::of(handler, SA_RESETHAND | SA_RESTART);
        let taken = SIGNALS.map(|signal| {
            action_of(signal).is_some_and(|now| now.handler != SIG_IGN) && set_action(signal, &ours)
        });
        EndSignals { _wake: wake, taken }
    }

    /// Whether a signal came since the last call.
    pub(crate) fn asked(&self) -> bool {
        ASKED.swap(false, Ordering::AcqRel)
    }
}

impl Drop for EndSignals {
    /// Restores the default action, so a signal without a loop ends the process.
    fn drop(&mut self) {
        for (signal, taken) in SIGNALS.into_iter().zip(self.taken) {
            if taken {
                set_action(signal, &SigAction::of(SIG_DFL, 0));
            }
        }
        WAKE.store(NO_FD, Ordering::Release);
    }
}
