//! The repeat of a held key. On Wayland the client does it, at the pace of
//! `wl_keyboard.repeat_info`.

use framebind_core::image::Zeroizing;

use crate::event_loop::TimerSetting;

/// A faster pace is slowed to this.
pub(crate) const MAX_REPEATS_PER_SECOND: i32 = 100;

/// The delay before the first repeat is clamped to this range.
pub(crate) const MIN_REPEAT_DELAY_MS: i32 = 100;
pub(crate) const MAX_REPEAT_DELAY_MS: i32 = 5_000;

const NS_PER_S: i64 = 1_000_000_000;
const NS_PER_MS: i64 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RepeatPace {
    /// Before the first repeat.
    delay_ns: i64,
    /// Between two repeats.
    period_ns: i64,
}

/// The held key and its timer. No `Debug`, because it tells what is typed. The key is wiped when
/// the repeat ends.
#[derive(Default)]
pub(super) struct Repeat {
    /// `None` until the compositor sends it, and when repeating is off.
    pace: Option<RepeatPace>,
    /// An evdev code.
    held: Zeroizing<Option<u32>>,
    /// The timer change the shell has not applied yet.
    change: Option<TimerSetting>,
}

impl Repeat {
    /// Handles `wl_keyboard.repeat_info`. A rate of 0 turns repeating off. Negative values, which
    /// the protocol does not allow, are ignored.
    pub(super) fn set_pace(&mut self, rate: i32, delay_ms: i32) {
        if rate < 0 || delay_ms < 0 {
            return;
        }
        if rate == 0 {
            self.pace = None;
            self.stop();
            return;
        }
        let delay_ms = delay_ms.clamp(MIN_REPEAT_DELAY_MS, MAX_REPEAT_DELAY_MS);
        self.pace = Some(RepeatPace {
            delay_ns: i64::from(delay_ms) * NS_PER_MS,
            period_ns: NS_PER_S / i64::from(rate.min(MAX_REPEATS_PER_SECOND)),
        });
    }

    /// Starts repeating `code` after the delay, instead of the key held before.
    pub(super) fn start(&mut self, code: u32) {
        self.stop();
        if let Some(pace) = self.pace {
            self.held = Zeroizing::new(Some(code));
            self.change = Some(TimerSetting::after_ns(pace.delay_ns));
        }
    }

    /// Cancels the timer and wipes the key.
    pub(super) fn stop(&mut self) {
        if self.is_running() {
            // The old value is wiped as it drops.
            self.held = Zeroizing::new(None);
            self.change = Some(TimerSetting::Cancel);
        }
    }

    /// The release of another key changes nothing.
    pub(super) fn release(&mut self, code: u32) {
        if *self.held == Some(code) {
            self.stop();
        }
    }

    /// Returns the key to repeat and sets the timer for the next time.
    pub(super) fn fired(&mut self) -> Option<u32> {
        let code = (*self.held)?;
        let pace = self.pace?;
        self.change = Some(TimerSetting::after_ns(pace.period_ns));
        Some(code)
    }

    pub(super) fn is_running(&self) -> bool {
        self.held.is_some()
    }

    #[cfg(test)]
    pub(super) fn is_wiped(&self) -> bool {
        self.held.is_none()
    }

    /// The change to make to the timer, if any.
    pub(super) fn take_change(&mut self) -> Option<TimerSetting> {
        self.change.take()
    }
}
