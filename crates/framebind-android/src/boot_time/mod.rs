//! The time since the phone booted, deep sleep included.
//!
//! `std::time::Instant` follows `CLOCK_MONOTONIC` on Android, which stops while the phone sleeps,
//! so a token's expiry measured with it comes late. This clock, `CLOCK_BOOTTIME`, keeps counting,
//! as `SystemClock.elapsedRealtimeNanos()` does.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const NANOS_PER_SECOND: i64 = 1_000_000_000;

/// The time since the phone booted, deep sleep included (`CLOCK_BOOTTIME`).
///
/// It never goes back. When the clock cannot be read it returns the last value, or zero before the
/// first good reading. Any thread may call it.
#[cfg(target_os = "android")]
#[must_use]
pub fn boot_time() -> Duration {
    static KEEPER: NeverBack = NeverBack::new();
    KEEPER.keep(read_boot_clock())
}

#[cfg(target_os = "android")]
fn read_boot_clock() -> Option<Duration> {
    // 7 in the NDK's headers, which fits `clockid_t`.
    const BOOT_CLOCK: ndk_sys::clockid_t = ndk_sys::CLOCK_BOOTTIME as ndk_sys::clockid_t;
    let mut ts = ndk_sys::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `clock_gettime` writes one `timespec` through its pointer, and `ts` is a valid,
    // writable one that lives across the call.
    let status = unsafe { ndk_sys::clock_gettime(BOOT_CLOCK, &mut ts) };
    if status != 0 {
        return None;
    }
    // Both Android targets are 64-bit, where `time_t` and `c_long` are `i64`.
    to_duration(ts.tv_sec, ts.tv_nsec)
}

/// `None` for a negative second or a nanosecond count outside `0..1_000_000_000`.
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

/// Keeps the largest reading seen, in nanoseconds.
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

    /// The largest reading so far, `reading` included.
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
