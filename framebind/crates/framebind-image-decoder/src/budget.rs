//! What one decode may spend in memory and time.
//!
//! Memory is worked out from the file's header and reserved before the buffers are made. Time and
//! cancellation are checked wherever a decoding package gives control back.

use std::cell::Cell;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use framebind_core::image::{ImageError, Zeroizing};
use framebind_core::plugin::CancelToken;

/// The most memory of one decode, with the packages' buffers and the decoded picture.
pub(crate) const MAX_DECODE_WORK_BYTES: u64 = 256 << 20;

/// Decodes that need more than this run one at a time. The image pool has two threads, so both
/// together hold at most 320 MiB beside the encoded files.
pub(crate) const LARGE_WORK_BYTES: u64 = 64 << 20;

/// The longest a decode runs, its wait for a turn included.
pub(crate) const MAX_DECODE_MS: u32 = 10_000;

/// Added to every estimate for what does not depend on the picture's size: a package's tables, and
/// the profile, EXIF block and other notes, each at most 64 KiB.
pub(crate) const FIXED_WORK_BYTES: u64 = 2 << 20;

/// Tests set lower limits and their own clock.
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

/// When a decode has to stop.
#[derive(Clone)]
pub(crate) struct Stop {
    cancel: CancelToken,
    clock: fn() -> Instant,
    ends: Instant,
}

impl Stop {
    ///
    /// # Errors
    ///
    /// [`ImageError::Cancelled`] once the token is cancelled, [`ImageError::TooManyPixels`] after
    /// [`MAX_DECODE_MS`].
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

/// Lets one large decode run at a time.
pub(crate) struct LargeWork {
    taken: Mutex<bool>,
    freed: Condvar,
}

impl LargeWork {
    /// How often a waiting decode checks its cancel token and its time.
    const WAIT_MS: u64 = 10;

    pub(crate) const fn new() -> LargeWork {
        LargeWork {
            taken: Mutex::new(false),
            freed: Condvar::new(),
        }
    }

    /// Ignores poison: the lock guards a single flag.
    fn lock(&self) -> MutexGuard<'_, bool> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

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

pub(crate) struct Budget<'a> {
    stop: Stop,
    work_bytes: u64,
    large: &'a LargeWork,
    /// Whether this decode holds the turn of `large`. Dropping the budget gives it back.
    has_turn: Cell<bool>,
}

impl<'a> Budget<'a> {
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

    pub(crate) fn check(&self) -> Result<(), ImageError> {
        self.stop.check()
    }

    /// Asks to hold `bytes` at the decode's peak. This is a maximum, not a sum: a later call
    /// replaces an earlier one. Past [`LARGE_WORK_BYTES`] it waits for the decode's turn.
    ///
    /// # Errors
    ///
    /// [`ImageError::TooManyPixels`] past the limit, and those of [`Stop::check`] while waiting.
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
/// [`ImageError::Platform`] when the memory cannot be allocated.
pub(crate) fn zeroed(len: usize) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| ImageError::Platform)?;
    buffer.resize(len, 0);
    Ok(Zeroizing::new(buffer))
}

/// Records what a decode reserved, to compare it with what the heap held.
#[cfg(any(test, fuzzing))]
pub(crate) mod probe {
    use std::cell::Cell;

    thread_local! {
        static RESERVED: Cell<u64> = const { Cell::new(0) };
    }

    pub(super) fn note(bytes: u64) {
        RESERVED.set(RESERVED.get().max(bytes));
    }

    /// The largest reservation granted on this thread since the last call.
    pub(crate) fn take_reserved() -> u64 {
        RESERVED.replace(0)
    }
}
