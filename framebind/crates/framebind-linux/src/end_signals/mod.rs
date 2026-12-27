//! `SIGTERM` and `SIGINT` as an ask for the window's close, so that an app a session or a terminal
//! ends goes through its close path: the app masked and wiped, a sensitive clip cleared where the
//! desktop lets it, the plugins closed.
//!
//! The handler sets a flag and writes to the loop's wake `eventfd`, and nothing else: both are
//! allowed in a signal handler. The event loop takes the flag at its next turn
//! ([`EndSignals::asked`]).
//!
//! Each signal is taken over once (`SA_RESETHAND`): a second one of its kind ends the process at
//! once, also while the close path hangs. A signal the parent ignores stays ignored (`nohup`, a
//! shell's background job). The handlers live as long as the event loop.
//!
//! `rustix` has no public `sigaction`, so the function and its `struct sigaction` are declared
//! here, in glibc's layout, which x86_64 and aarch64 share (`tests.rs` holds it to the headers).

use std::ffi::{c_int, c_void};
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

#[cfg(test)]
mod tests;

const SIGINT: c_int = 2;
const SIGTERM: c_int = 15;
/// Both signals the host takes over.
const SIGNALS: [c_int; 2] = [SIGINT, SIGTERM];

/// The default action again once the handler was entered.
const SA_RESETHAND: c_int = c_int::MIN;
/// A system call the signal comes into goes on.
const SA_RESTART: c_int = 0x1000_0000;

/// The handler values that are no function: the default action, and ignored.
const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;

/// No descriptor to write to.
const NO_FD: i32 = -1;

/// glibc's `struct sigaction` (`bits/sigaction.h`): the handler, a `sigset_t` of 1,024 bits, the
/// flags and the restorer, which glibc sets itself.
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
    /// `int sigaction(int signum, const struct sigaction *act, struct sigaction *oldact)`.
    fn sigaction(signal: c_int, new: *const SigAction, old: *mut SigAction) -> c_int;
    /// `ssize_t write(int fd, const void *buf, size_t count)`, for the handler.
    fn write(fd: c_int, bytes: *const c_void, count: usize) -> isize;
    /// Where glibc keeps the calling thread's `errno`.
    fn __errno_location() -> *mut c_int;
}

/// A signal came and the loop has not taken it.
static ASKED: AtomicBool = AtomicBool::new(false);
/// The loop's wake `eventfd`, or [`NO_FD`].
static WAKE: AtomicI32 = AtomicI32::new(NO_FD);

/// The handler, on whatever thread the signal comes to.
extern "C" fn end_asked(_: c_int) {
    ASKED.store(true, Ordering::Release);
    let wake = WAKE.load(Ordering::Acquire);
    if wake == NO_FD {
        return;
    }
    let one = 1u64.to_ne_bytes();
    // SAFETY: `write` and the read of `errno`'s place are async-signal-safe; the bytes outlive the
    // call. The interrupted code may be about to read its own `errno`, so it is put back. A
    // descriptor that is closed or full only makes the write fail, which changes nothing: the flag
    // is set.
    unsafe {
        let errno = __errno_location();
        let before = *errno;
        write(wake, one.as_ptr().cast(), one.len());
        *errno = before;
    }
}

/// Asks the running loop for its close, as a signal would; false when no loop takes signals. The
/// machine tests' closer (`crate::accessibility`): only this process's window closes.
#[cfg(test)]
pub(crate) fn ask_close() -> bool {
    if WAKE.load(Ordering::Acquire) == NO_FD {
        return false;
    }
    end_asked(0);
    true
}

/// The action of `signal` now.
fn action_of(signal: c_int) -> Option<SigAction> {
    let mut now = SigAction::of(SIG_DFL, 0);
    // SAFETY: no new action is given, and the call writes only the `struct sigaction` it is handed,
    // which has the C type's layout.
    let read = unsafe { sigaction(signal, std::ptr::null(), &raw mut now) };
    (read == 0).then_some(now)
}

/// Makes `action` the one of `signal`; false when the kernel refuses.
fn set_action(signal: c_int, action: &SigAction) -> bool {
    // SAFETY: `action` has the C type's layout and outlives the call, and its handler is
    // `SIG_DFL` or `end_asked`, a function of the type the signal is handled with that does only
    // what a handler may.
    unsafe { sigaction(signal, action, std::ptr::null_mut()) == 0 }
}

/// The two signals, taken over while this lives. One at a time in a process.
pub(crate) struct EndSignals {
    /// The descriptor the handler writes to, kept open as long as it may.
    _wake: Arc<OwnedFd>,
    taken: [bool; SIGNALS.len()],
}

impl EndSignals {
    /// Takes the signals over; each wakes the loop through `wake`, its `eventfd`. One the process
    /// was started to ignore stays ignored, and one the kernel refuses keeps its default action.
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

    /// Whether a signal asked for the close since the last call.
    pub(crate) fn asked(&self) -> bool {
        ASKED.swap(false, Ordering::AcqRel)
    }
}

impl Drop for EndSignals {
    /// The default action again: with no loop to take the flag, a signal ends the process.
    fn drop(&mut self) {
        for (signal, taken) in SIGNALS.into_iter().zip(self.taken) {
            if taken {
                set_action(signal, &SigAction::of(SIG_DFL, 0));
            }
        }
        WAKE.store(NO_FD, Ordering::Release);
    }
}
