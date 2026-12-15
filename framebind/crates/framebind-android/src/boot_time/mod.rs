//! The time since the phone booted, counting deep sleep: [`boot_time`] reads `CLOCK_BOOTTIME`.
//!
//! `std::time::Instant` on Android follows `CLOCK_MONOTONIC` (Rust 1.100.1,
//! `library/std/src/sys/time/unix.rs`), which stops while the phone sleeps, so a token's expiry or
//! a short window measured with it runs late by the time slept. `CLOCK_BOOTTIME` keeps counting;
//! its native twin is `SystemClock.elapsedRealtimeNanos()`.
//!
//! The conversion and the never-back keeper are compiled on every target so their tests run on
//! the host; only the clock call is Android-only.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const NANOS_PER_SECOND: i64 = 1_000_000_000;

/// The time since the phone booted, deep sleep included (`CLOCK_BOOTTIME`). It never goes back:
/// a reading smaller than an earlier one returns the earlier one, and a reading that fails or
/// is out of range returns the last value (zero before the first good reading). Any thread may call it.
#[cfg(target_os = "android")]
#[must_use]
pub fn boot_time() -> Duration {
    static KEEPER: NeverBack = NeverBack::new();
    KEEPER.keep(read_boot_clock())
}

/// One reading of `CLOCK_BOOTTIME`, or `None` when the call fails or returns a value out of range.
#[cfg(target_os = "android")]
fn read_boot_clock() -> Option<Duration> {
    // `CLOCK_BOOTTIME` is 7 in the NDK's headers, which fits `clockid_t` (an `i32`).
    const BOOT_CLOCK: ndk_sys::clockid_t = ndk_sys::CLOCK_BOOTTIME as ndk_sys::clockid_t;
    let mut ts = ndk_sys::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `clock_gettime` writes one `timespec` through its pointer and touches no other
    // memory; `ts` is a valid, writable, aligned `timespec` that lives across the call.
    let status = unsafe { ndk_sys::clock_gettime(BOOT_CLOCK, &mut ts) };
    if status != 0 {
        return None;
    }
    // Both Android targets built (arm64-v8a, x86_64) are 64-bit, where `time_t` and `c_long`
    // are `i64`.
    to_duration(ts.tv_sec, ts.tv_nsec)
}

/// A `timespec` reading as a `Duration`, or `None` for a negative second or a nanosecond count
/// outside `0..1_000_000_000`.
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "only boot_time calls it, and boot_time is Android-only"
    )
)]
fn to_duration(sec: i64, nsec: i64) -> Option<Duration> {
    let sec = u64::try_from(sec).ok()?;
    if !(0..NANOS_PER_SECOND).contains(&nsec) {
        return None;
    }
    let nsec = u32::try_from(nsec).ok()?;
    Some(Duration::new(sec, nsec))
}

/// Keeps the largest reading seen, in nanoseconds, so the clock it serves never goes back.
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "only boot_time calls it, and boot_time is Android-only"
    )
)]
struct NeverBack {
    largest_ns: AtomicU64,
}

#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "only boot_time calls it, and boot_time is Android-only"
    )
)]
impl NeverBack {
    const fn new() -> Self {
        Self {
            largest_ns: AtomicU64::new(0),
        }
    }

    /// The larger of `reading` and every earlier reading; the last value for `None`. A reading
    /// past `u64::MAX` nanoseconds (about 584 years) is held at that bound.
    fn keep(&self, reading: Option<Duration>) -> Duration {
        let largest = match reading {
            Some(reading) => {
                let ns = u64::try_from(reading.as_nanos()).unwrap_or(u64::MAX);
                self.largest_ns.fetch_max(ns, Ordering::Relaxed).max(ns)
            }
            None => self.largest_ns.load(Ordering::Relaxed),
        };
        Duration::from_nanos(largest)
    }
}

#[cfg(test)]
mod tests;
