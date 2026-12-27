//! The plugin's [`LiveSurface`] on Linux, over the desktop portal's
//! `org.freedesktop.portal.Notification` on the session bus, through `zbus`.
//!
//! `framebind_portal`'s module `notification` makes the calls, and waits for at most
//! [`MAX_NOTIFY_CALL_MS`](framebind_portal::notification::MAX_NOTIFY_CALL_MS) in each. What is here
//! is what a live update shows, and what an answer of the portal's means to the engine. A removal
//! proves nothing about the screen, so it is [`Removal::Asked`], and the engine makes it twice.
//!
//! **A post that its show gave up on** can land later. The thread `framebind-live-late` waits for
//! its answer and tells the engine. It is made for that alone, one for each slot at most, and ends
//! with the answer, the connection or the half's close. Meanwhile the slot sends no other post, and
//! its removal, which would come too soon, has failed.
//!
//! **Who the app is.** The portal keeps notifications by app id and name, so `framebind-portal`
//! tells it the app's id before each call here.

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread;

use framebind_core::plugin::{HALF_FAILED_CODE, PluginError};
use framebind_plugin_live_update::platform::{
    LatePost, LiveSurface, OnAccess, Outcome, PostedContent, Removal, ShowReply,
};
use framebind_plugin_live_update::{Access, MAX_LIVE_UPDATES, Promotion, PromotionAccess};
use framebind_portal::notification::{
    ConnectionLife, LateAnswer, Notices, Priority, RemovalAnswer, ShowAnswer,
};
use framebind_text::unwind::drop_panic_payload;

use crate::half::OnClose;
use crate::portal_notice::notice;

#[cfg(test)]
mod tests;

/// The thread that waits for the answer of a post that its show gave up on.
const LATE_THREAD: &str = "framebind-live-late";

/// The start of the names of the plugin's notifications. Another one would no longer reach what an
/// earlier version of the app left on screen.
const NAME_PREFIX: &str = "framebind-live-update";

/// The portal's notifications as the plugin's live statuses.
pub(crate) struct PortalSurface {
    notices: Arc<Notices<MAX_LIVE_UPDATES>>,
}

impl PortalSurface {
    /// A surface over the session bus. It connects to nothing.
    pub(crate) fn new() -> PortalSurface {
        PortalSurface::over(Notices::new(
            NAME_PREFIX,
            ConnectionLife::WhileShown,
            drop_panic_payload,
        ))
    }

    fn over(notices: Notices<MAX_LIVE_UPDATES>) -> PortalSurface {
        PortalSurface {
            notices: Arc::new(notices),
        }
    }

    /// What the half calls as it closes: a show under way posts nothing more, and the connection
    /// ends with the last removal.
    pub(crate) fn on_close(&self) -> OnClose {
        let notices = Arc::clone(&self.notices);
        Box::new(move || notices.close())
    }

    /// Has the portal remove what `slots` hold.
    fn remove(&self, slots: Range<usize>) -> Result<Removal, PluginError> {
        match self.notices.remove(slots) {
            // The engine keeps the time and asks again by slots, so the value is not handed back:
            // the removal it asks for then is the second one all the same.
            RemovalAnswer::Asked(_) | RemovalAnswer::Done => Ok(Removal::Asked),
            RemovalAnswer::NothingToRemove => Ok(Removal::Done),
            _ => Err(failed()),
        }
    }
}

impl LiveSurface for PortalSurface {
    /// The portal tells no app whether its notifications show.
    fn access(&self) -> Result<Access, PluginError> {
        Ok(Access::new(true, PromotionAccess::Unsupported, 0))
    }

    /// There is no such dialog: the portal takes a first post without asking.
    fn request_notifications(&self, on_access: OnAccess) {
        on_access(self.access());
    }

    fn open_promotion_settings(&self) -> Result<bool, PluginError> {
        Ok(false)
    }

    /// The hint that asks for it may be ignored, and a portal of version 1 has none.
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
        let priority = if is_first {
            Priority::Normal
        } else {
            Priority::Low
        };
        let outcome = match self.notices.show(slot, &notice(content, priority)) {
            ShowAnswer::Shown => Outcome::Shown,
            ShowAnswer::NotificationsOff => Outcome::NotificationsOff,
            ShowAnswer::Late(answer) => {
                wait_for_late(answer, late);
                return Err(failed());
            }
            _ => return Err(failed()),
        };
        Ok(ShowReply {
            outcome,
            promotion: Promotion::Unsupported,
        })
    }

    fn end(&self, slot: usize) -> Result<Removal, PluginError> {
        self.remove(slot..slot + 1)
    }

    fn end_all(&self) -> Result<Removal, PluginError> {
        self.remove(0..MAX_LIVE_UPDATES)
    }
}

/// Waits for the answer of a post on a thread of its own, and tells the engine when it landed, or
/// may have: the portal or the connection went first. When the system starts no thread, or the half
/// closes, nothing tells it: the removals that the failed show has the engine make are the last.
fn wait_for_late(answer: Box<LateAnswer<MAX_LIVE_UPDATES>>, late: LatePost) {
    let body = move || {
        if answer.wait() {
            late.landed();
        }
    };
    // A thread that was not started drops `body`, and with it the answer.
    let _ = thread::Builder::new()
        .name(LATE_THREAD.to_owned())
        .spawn(move || caught(body));
}

/// Runs `body`, and drops the payload of a panic in it (guideline 53).
fn caught<T>(body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}

fn failed() -> PluginError {
    PluginError::Plugin {
        code: HALF_FAILED_CODE,
        message: "the desktop's notifications did not answer".to_owned(),
    }
}
