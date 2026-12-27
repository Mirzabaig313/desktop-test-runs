//! What one decode may spend: working memory, time, and the patience of who asked for it.
//!
//! The memory is worked out from the file's own numbers before anything is made from them, and
//! [`Budget::reserve`] refuses a decode that would pass its limit. The time and the cancel are
//! asked at the points where a format's package gives control back: [`Budget::check`].
//!
//! Two decodes may run at once, on the two threads of the image pool. Only one of them may hold
//! more than [`LARGE_WORK_BYTES`]: a second one that needs as much waits for its turn
//! ([`LargeWork`]), so both together hold at most 320 MiB, the two encoded files left out.

use std::cell::Cell;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use framebind_core::image::{ImageError, Zeroizing};
use framebind_core::plugin::CancelToken;

/// The most working memory of one decode, the packages' buffers and the decoded picture included:
/// 256 MiB. A picture that would need more is refused [`ImageError::TooManyPixels`] before its
/// buffers are made.
pub(crate) const MAX_DECODE_WORK_BYTES: u64 = 256 << 20;

/// A decode that holds more than this is a large one, and one large decode runs at a time: 64 MiB.
pub(crate) const LARGE_WORK_BYTES: u64 = 64 << 20;

/// The longest one decode runs, its wait for a turn included, in ms. Past it the decode ends with
/// [`ImageError::TooManyPixels`] at its next check.
pub(crate) const MAX_DECODE_MS: u32 = 10_000;

/// What every estimate adds for the parts whose size no picture changes: a package's tables and
/// states, and the profile, the EXIF block and the other notes in a file it keeps, each of which is
/// held to 64 KiB.
pub(crate) const FIXED_WORK_BYTES: u64 = 2 << 20;

/// The limits a decoder holds its decodes to. The tests make smaller ones and a clock of their own.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) work_bytes: u64,
    pub(crate) clock: fn() -> Instant,
}

impl Limits {
    pub(crate) const SHIPPED: Limits = Limits {
        work_bytes: MAX_DECODE_WORK_BYTES,
        clock: Instant::now,
    };
}

/// When a decode has to stop. A package that polls it owns a clone.
#[derive(Clone)]
pub(crate) struct Stop {
    cancel: CancelToken,
    clock: fn() -> Instant,
    ends: Instant,
}

impl Stop {
    /// Whether the decode may go on.
    ///
    /// # Errors
    ///
    /// [`ImageError::Cancelled`] once the token is cancelled; [`ImageError::TooManyPixels`] once
    /// [`MAX_DECODE_MS`] have passed.
    pub(crate) fn check(&self) -> Result<(), ImageError> {
        if self.cancel.is_cancelled() {
            return Err(ImageError::Cancelled);
        }
        if (self.clock)() >= self.ends {
            return Err(ImageError::TooManyPixels);
        }
        Ok(())
    }
}

/// Which decode of a decoder is the large one.
pub(crate) struct LargeWork {
    taken: Mutex<bool>,
    freed: Condvar,
}

impl LargeWork {
    /// How long a waiting decode sleeps between two looks at its cancel and its time.
    const WAIT_MS: u64 = 10;

    pub(crate) const fn new() -> LargeWork {
        LargeWork {
            taken: Mutex::new(false),
            freed: Condvar::new(),
        }
    }

    /// Only the flag is read and set under the lock, so a poisoned one is whole.
    fn lock(&self) -> MutexGuard<'_, bool> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until no other large decode runs, and makes the caller's the one that does.
    fn take_turn(&self, stop: &Stop) -> Result<(), ImageError> {
        let mut taken = self.lock();
        while *taken {
            stop.check()?;
            let step = Duration::from_millis(LargeWork::WAIT_MS);
            let woken = self.freed.wait_timeout(taken, step);
            taken = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
        *taken = true;
        Ok(())
    }

    fn give_back(&self) {
        *self.lock() = false;
        self.freed.notify_one();
    }
}

/// One decode's limits, running.
pub(crate) struct Budget<'a> {
    stop: Stop,
    work_bytes: u64,
    large: &'a LargeWork,
    /// Whether this is the large decode of `large`. It is until the budget drops, on a panic too.
    has_turn: Cell<bool>,
}

impl<'a> Budget<'a> {
    /// The budget of a decode that starts now, beside the others that share `large`.
    pub(crate) fn new(limits: Limits, cancel: &CancelToken, large: &'a LargeWork) -> Budget<'a> {
        Budget {
            stop: Stop {
                cancel: cancel.clone(),
                clock: limits.clock,
                ends: (limits.clock)() + Duration::from_millis(MAX_DECODE_MS.into()),
            },
            work_bytes: limits.work_bytes,
            large,
            has_turn: Cell::new(false),
        }
    }

    pub(crate) fn stop(&self) -> &Stop {
        &self.stop
    }

    /// Whether the decode may go on: [`Stop::check`].
    pub(crate) fn check(&self) -> Result<(), ImageError> {
        self.stop.check()
    }

    /// Whether the decode may hold `bytes` at its fullest moment. Nothing is counted down: each
    /// format works out its own fullest moment and asks once, or again with a larger number. Past
    /// [`LARGE_WORK_BYTES`] it waits for the decode's turn, before the memory is made.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooManyPixels`] past the limit, and what ends the wait: [`Stop::check`]'s.
    pub(crate) fn reserve(&self, bytes: u64) -> Result<(), ImageError> {
        if bytes > self.work_bytes {
            return Err(ImageError::TooManyPixels);
        }
        if bytes > LARGE_WORK_BYTES && !self.has_turn.get() {
            self.large.take_turn(&self.stop)?;
            self.has_turn.set(true);
        }
        #[cfg(any(test, fuzzing))]
        probe::note(bytes);
        Ok(())
    }
}

impl Drop for Budget<'_> {
    fn drop(&mut self) {
        if self.has_turn.get() {
            self.large.give_back();
        }
    }
}

/// A buffer of `len` zeros that wipes itself.
///
/// # Errors
///
/// [`ImageError::Platform`] when the memory is refused.
pub(crate) fn zeroed(len: usize) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| ImageError::Platform)?;
    buffer.resize(len, 0);
    Ok(Zeroizing::new(buffer))
}

/// What the last decode on this thread was allowed to hold, for the tests and the fuzz target that
/// compare it with what the heap held.
#[cfg(any(test, fuzzing))]
pub(crate) mod probe {
    use std::cell::Cell;

    thread_local! {
        static RESERVED: Cell<u64> = const { Cell::new(0) };
    }

    pub(super) fn note(bytes: u64) {
        RESERVED.set(RESERVED.get().max(bytes));
    }

    /// The largest number reserved since the last call. One that was refused is not in it.
    pub(crate) fn take_reserved() -> u64 {
        RESERVED.replace(0)
    }
}
