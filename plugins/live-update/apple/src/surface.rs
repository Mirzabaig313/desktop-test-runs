//! The plugin's [`LiveSurface`] on Apple systems: which of the two shows a live update, a Live
//! Activity or a notification.
//!
//! A live update keeps the one its first show took, so it never shows twice. One that ActivityKit
//! refuses for good (the app has no entitlement, say) is a notification from that show on. An end goes to both: a
//! slot's last run, or an earlier try, may have used the other.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_notice_center::wait::{Bound, Done, ask};
use framebind_notice_center::{Authorization, Notices};
use framebind_plugin_live_update::platform::{
    LatePost, LiveSurface, OnAccess, PostedContent, Removal, ShowReply,
};
use framebind_plugin_live_update::{Access, MAX_LIVE_UPDATES, Promotion, PromotionAccess};

use crate::activity::{
    self, ANSWER_DONE, ANSWER_OUT_OF_TIME, ANSWER_UNAVAILABLE, Activities, ActivityContent, Forget,
};
use crate::failure::failed;
use crate::half::OnClose;
use crate::notice;

/// The longest one call waits for the app's Swift code, in milliseconds: it waits for ActivityKit in
/// turn. A show past it is answered as failed, and ended if it is posted after all.
pub(crate) const MAX_SHIM_WAIT_MS: u32 = 10_000;

pub(crate) struct AppleSurface {
    pub(crate) notices: Arc<Notices>,
    /// `None` on the Mac and on Catalyst, which have no Live Activities.
    activities: Option<Arc<dyn Activities>>,
    /// How each slot's live update is promoted, since its first show: `Promoted` is a Live
    /// Activity, any other a notification. Locked to read or set one only.
    promotions: Mutex<[Promotion; MAX_LIVE_UPDATES]>,
    shim_wait: Duration,
}

impl AppleSurface {
    pub(crate) fn new(notices: Notices, activities: Option<Arc<dyn Activities>>) -> AppleSurface {
        AppleSurface {
            notices: Arc::new(notices),
            activities,
            promotions: Mutex::new([Promotion::Unsupported; MAX_LIVE_UPDATES]),
            shim_wait: Duration::from_millis(MAX_SHIM_WAIT_MS.into()),
        }
    }

    /// What the half calls as it closes: a show that waits posts nothing more.
    pub(crate) fn on_close(&self) -> OnClose {
        let notices = Arc::clone(&self.notices);
        Box::new(move || notices.close())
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

    /// Shows `content` as a Live Activity: ActivityKit's answer, `None` past the wait, and `late`
    /// again when nothing was posted.
    fn show_activity(
        &self,
        activities: &dyn Activities,
        slot: usize,
        is_first: bool,
        content: &PostedContent<'_>,
        late: LatePost,
    ) -> (Option<i32>, Option<LatePost>) {
        let late = Arc::new(Mutex::new(Some(late)));
        let take = |late: &Mutex<Option<LatePost>>| {
            late.lock().unwrap_or_else(PoisonError::into_inner).take()
        };
        let for_answer = Arc::clone(&late);
        let content = ActivityContent::of(content);
        let answer = ask(|done| {
            let done = move |answer| {
                if answer == ANSWER_DONE
                    && let Some(late) = take(&for_answer)
                {
                    late.landed();
                }
                done(answer);
            };
            activities.show(slot, is_first, &content, Box::new(done));
        });
        let answer = answer.wait(&Bound::of(self.shim_wait));
        // Past the wait it stays with the completion, which can still come.
        let unused = answer.and_then(|_| take(&late));
        (answer, unused)
    }

    /// The live update in `slot`, which ActivityKit refused for good, is a notification from now on.
    /// How it is promoted then: the user can have turned Live Activities off since the look.
    fn keeps_to_notifications(&self, slot: usize, activities: &dyn Activities) -> Promotion {
        let promotion = match activity::promotion(activities.access()) {
            Promotion::Promoted => Promotion::Unsupported,
            off => off,
        };
        let mut promotions = self
            .promotions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        promotions[slot] = promotion;
        promotion
    }

    /// Ends live updates in both places: the notifications of `slots`, and the activities that `end`
    /// asks for. Both are asked before either is waited for.
    fn end_both(
        &self,
        slots: &[usize],
        end: impl FnOnce(&dyn Activities, bool, Done<i32>) -> Forget,
    ) -> Result<Removal, PluginError> {
        let notice = self.notices.begin_removal(slots);
        let bound = Bound::of(self.shim_wait);
        let activity = self.activities.as_deref().map(|activities| {
            let mut forget = None;
            // Read last: the notifications' own task can have run out since.
            let answer = ask(|done| {
                forget = Some(end(activities, self.notices.may_hold_app(), done));
            });
            (answer, forget)
        });
        // First, since it looks again while it waits. The activity's bound runs meanwhile.
        let notice = notice::removal(notice.finish());
        let activity = activity.map_or(Ok(Removal::Done), |(answer, forget)| {
            let answer = answer.wait(&bound);
            // The engine makes an end again that has no answer in time: a later answer says nothing.
            if let Some(forget) = forget {
                forget();
            }
            let answer = answer.ok_or_else(|| failed("no answer from ActivityKit"))?;
            if answer == ANSWER_OUT_OF_TIME {
                self.notices.background_time_ended();
            }
            activity::removal(answer)
        });
        both(activity, notice)
    }
}

/// What an app may do, with this answer about notifications.
fn access(notifications: Authorization, activities: Option<&Arc<dyn Activities>>) -> Access {
    let promotion = activities.map_or(PromotionAccess::Unsupported, |activities| {
        activity::promotion_access(activities.access())
    });
    Access::new(notifications == Authorization::Allowed, promotion, 0)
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
        let notifications = self.notices.authorization().map_err(notice::error)?;
        Ok(access(notifications, self.activities.as_ref()))
    }

    fn request_notifications(&self, on_access: OnAccess) {
        let activities = self.activities.clone();
        self.notices
            .request_authorization(Box::new(move |notifications| {
                let access = notifications.map(|allowed| access(allowed, activities.as_ref()));
                on_access(access.map_err(notice::error));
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
        if self.notices.is_closing() {
            return Err(PluginError::HostGone);
        }
        let promotion = self.promotion(slot, is_first);
        let activities = self.activities.as_ref();
        let Some(activities) = activities.filter(|_| promotion == Promotion::Promoted) else {
            let outcome = notice::show(&self.notices, slot, is_first, content, late)?;
            return Ok(ShowReply { outcome, promotion });
        };
        let (answer, late) = self.show_activity(activities.as_ref(), slot, is_first, content, late);
        if let (Some(ANSWER_UNAVAILABLE), Some(late)) = (answer, late) {
            let promotion = self.keeps_to_notifications(slot, activities.as_ref());
            let outcome = notice::show(&self.notices, slot, is_first, content, late)?;
            return Ok(ShowReply { outcome, promotion });
        }
        let answer = answer.ok_or_else(|| failed("no answer from ActivityKit"))?;
        let outcome = activity::show_outcome(answer)?;
        Ok(ShowReply { outcome, promotion })
    }

    fn end(&self, slot: usize) -> Result<Removal, PluginError> {
        self.end_both(&[slot], |activities, holds, done| {
            activities.end(slot, holds, done)
        })
    }

    fn end_all(&self) -> Result<Removal, PluginError> {
        let slots: [usize; MAX_LIVE_UPDATES] = std::array::from_fn(|slot| slot);
        self.end_both(&slots, |activities, holds, done| {
            activities.end_all(holds, done)
        })
    }
}
