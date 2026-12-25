//! The repeat of a held key. On Wayland it is the client's: the compositor says how fast
//! (`wl_keyboard.repeat_info`), and the host times it with a timer that runs only while a key is
//! held.

use framebind_core::image::Zeroizing;

use crate::event_loop::TimerSetting;

/// The fastest repeat, in repeats a second; a compositor that asks for more gets this.
pub(crate) const MAX_REPEATS_PER_SECOND: i32 = 100;

/// The shortest and the longest wait before a held key repeats; a compositor's delay is held
/// between them.
pub(crate) const MIN_REPEAT_DELAY_MS: i32 = 100;
pub(crate) const MAX_REPEAT_DELAY_MS: i32 = 5_000;

const NS_PER_S: i64 = 1_000_000_000;
const NS_PER_MS: i64 = 1_000_000;

/// How a held key repeats, within the limits above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RepeatPace {
    /// The wait before the first repeat.
    delay_ns: i64,
    /// The wait between two repeats.
    period_ns: i64,
}

/// The held key that repeats, and what its timer does next.
///
/// No `Debug`: which key is held tells what is typed. The key is wiped when the repeat ends.
#[derive(Default)]
pub(super) struct Repeat {
    /// `None` until the compositor has said, and when it turned repeating off.
    pace: Option<RepeatPace>,
    /// The evdev code of the key.
    held: Zeroizing<Option<u32>>,
    /// The change of the timer the shell has not made yet.
    change: Option<TimerSetting>,
}

impl Repeat {
    /// Takes a `wl_keyboard.repeat_info`: from the next wait on. A rate of 0 turns repeating off.
    /// A negative number, which the protocol does not allow, changes nothing.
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

    /// The key `code` went down and repeats after the delay, in place of the one held before.
    pub(super) fn start(&mut self, code: u32) {
        self.stop();
        if let Some(pace) = self.pace {
            self.held = Zeroizing::new(Some(code));
            self.change = Some(TimerSetting::after_ns(pace.delay_ns));
        }
    }

    /// Ends the repeat: the timer is cancelled and the key wiped.
    pub(super) fn stop(&mut self) {
        if self.is_running() {
            // The old value wipes itself as it drops.
            self.held = Zeroizing::new(None);
            self.change = Some(TimerSetting::Cancel);
        }
    }

    /// The key `code` went up. Another key's repeat goes on.
    pub(super) fn release(&mut self, code: u32) {
        if *self.held == Some(code) {
            self.stop();
        }
    }

    /// The timer fired: the key to repeat, with the timer set for the next one.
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

    /// What to do with the timer, once for each change.
    pub(super) fn take_change(&mut self) -> Option<TimerSetting> {
        self.change.take()
    }
}
