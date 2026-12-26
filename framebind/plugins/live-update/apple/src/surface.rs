//! The plugin's [`LiveSurface`] on Apple systems: which of the two shows a live update, a Live
//! Activity or a notification.
//!
//! A live update keeps the one its first show took, so it never shows twice. An end goes to both: a
//! slot's last run, or an earlier try, may have used the other.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_plugin_live_update::platform::{
    LatePost, LiveSurface, OnAccess, PostedContent, Removal, ShowReply,
};
use framebind_plugin_live_update::{Access, MAX_LIVE_UPDATES, Promotion, PromotionAccess};

use crate::activity::{self, ANSWER_DONE, Activities, ActivityContent, Forget};
use crate::notifier::Notifier;
use crate::wait::{Bound, Done, ask, failed};

/// The longest one call waits for the app's Swift code, in milliseconds: it waits for ActivityKit in
/// turn. A show past it is answered as failed, and ended if it is posted after all.
pub(crate) const MAX_SHIM_WAIT_MS: u32 = 10_000;

pub(crate) struct AppleSurface {
    notifier: Notifier,
    /// `None` on the Mac and on Catalyst, which have no Live Activities.
    activities: Option<Arc<dyn Activities>>,
    /// How each slot's live update is promoted, since its first show: `Promoted` is a Live
    /// Activity, any other a notification. Locked to read or set one only.
    promotions: Mutex<[Promotion; MAX_LIVE_UPDATES]>,
    shim_wait: Duration,
}

impl AppleSurface {
    pub(crate) fn new(notifier: Notifier, activities: Option<Arc<dyn Activities>>) -> AppleSurface {
        AppleSurface {
            notifier,
            activities,
            promotions: Mutex::new([Promotion::Unsupported; MAX_LIVE_UPDATES]),
            shim_wait: Duration::from_millis(MAX_SHIM_WAIT_MS.into()),
        }
    }

    /// What the half sets when it closes.
    pub(crate) fn closing(&self) -> Arc<AtomicBool> {
        self.notifier.closing()
    }

    /// The same surface, which waits for the Swift code no longer than `wait`.
    #[cfg(test)]
    pub(crate) fn with_shim_wait(self, wait: Duration) -> AppleSurface {
        AppleSurface {
            shim_wait: wait,
            ..self
        }
    }

    /// How the live update in `slot` is promoted; a first show decides it.
    fn promotion(&self, slot: usize, is_first: bool) -> Promotion {
        let first = is_first.then(|| {
            let activities = self.activities.as_ref();
            activities.map_or(Promotion::Unsupported, |activities| {
                activity::promotion(activities.access())
            })
        });
        // No code of anyone else's runs under the lock, so a poisoned one is whole.
        let mut promotions = self
            .promotions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(first) = first {
            promotions[slot] = first;
        }
        promotions[slot]
    }

    /// Ends live updates in both places: the notifications of `slots`, and the activities that `end`
    /// asks for. Both are asked before either is waited for.
    fn end_both(
        &self,
        slots: &[usize],
        end: impl FnOnce(&dyn Activities, Done<i32>) -> Forget,
    ) -> Result<Removal, PluginError> {
        let notice = self.notifier.begin_end(slots);
        let bound = Bound::of(self.shim_wait);
        let activity = self.activities.as_deref().map(|activities| {
            let mut forget = None;
            let answer = ask(|done| forget = Some(end(activities, done)));
            (answer, forget)
        });
        // First, since it looks again while it waits. The activity's bound runs meanwhile.
        let notice = notice.finish();
        let activity = activity.map_or(Ok(Removal::Done), |(answer, forget)| {
            let answer = answer.wait(&bound);
            // The engine makes an end again that has no answer in time: a later answer says nothing.
            if let Some(forget) = forget {
                forget();
            }
            let answer = answer.ok_or_else(|| failed("no answer from ActivityKit"))?;
            activity::removal(answer)
        });
        both(activity, notice)
    }
}

/// What an app may do, when it may post notifications or not.
fn access(notifications: bool, activities: Option<&Arc<dyn Activities>>) -> Access {
    let promotion = activities.map_or(PromotionAccess::Unsupported, |activities| {
        activity::promotion_access(activities.access())
    });
    Access::new(notifications, promotion, 0)
}

/// The removal of a live update from both places: done when both are.
fn both(
    activity: Result<Removal, PluginError>,
    notice: Result<Removal, PluginError>,
) -> Result<Removal, PluginError> {
    match (activity?, notice?) {
        (Removal::Done, Removal::Done) => Ok(Removal::Done),
        _ => Ok(Removal::Asked),
    }
}

impl LiveSurface for AppleSurface {
    fn access(&self) -> Result<Access, PluginError> {
        let notifications = self.notifier.is_allowed()?;
        Ok(access(notifications, self.activities.as_ref()))
    }

    fn request_notifications(&self, on_access: OnAccess) {
        let activities = self.activities.clone();
        self.notifier.request(Box::new(move |notifications| {
            on_access(notifications.map(|allowed| access(allowed, activities.as_ref())));
        }));
    }

    fn open_promotion_settings(&self) -> Result<bool, PluginError> {
        let Some(activities) = &self.activities else {
            return Ok(false);
        };
        activities.open_settings();
        Ok(true)
    }

    /// Apple has no such setting for one notification or activity.
    fn keeps_off_lock_screen(&self) -> bool {
        false
    }

    fn show(
        &self,
        slot: usize,
        is_first: bool,
        content: &PostedContent<'_>,
        late: LatePost,
    ) -> Result<ShowReply, PluginError> {
        if self.notifier.is_closing() {
            return Err(PluginError::HostGone);
        }
        let promotion = self.promotion(slot, is_first);
        let activities = self.activities.as_ref();
        let outcome = match activities.filter(|_| promotion == Promotion::Promoted) {
            Some(activities) => {
                let content = ActivityContent::of(content);
                let answer = ask(|done| {
                    let done = move |answer| {
                        if answer == ANSWER_DONE {
                            late.landed();
                        }
                        done(answer);
                    };
                    activities.show(slot, is_first, &content, Box::new(done));
                });
                answer
                    .wait(&Bound::of(self.shim_wait))
                    .ok_or_else(|| failed("no answer from ActivityKit"))
                    .and_then(activity::show_outcome)
            }
            None => self.notifier.show(slot, is_first, content, late),
        };
        outcome.map(|outcome| ShowReply { outcome, promotion })
    }

    fn end(&self, slot: usize) -> Result<Removal, PluginError> {
        self.end_both(&[slot], |activities, done| activities.end(slot, done))
    }

    fn end_all(&self) -> Result<Removal, PluginError> {
        let slots: [usize; MAX_LIVE_UPDATES] = std::array::from_fn(|slot| slot);
        self.end_both(&slots, |activities, done| activities.end_all(done))
    }
}
