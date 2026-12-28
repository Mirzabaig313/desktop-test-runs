//! The plugin's [`NoticeSurface`] on Apple systems, over the app's notification center.
//! `framebind-notice-center` makes the calls, waits for at most [`MAX_NOTICE_WAIT_MS`] in each, or
//! [`MAX_DUE_SHOW_WAIT_MS`] in a show at the due time of what it replaces, and knows when a
//! notification is gone.
//!
//! A scheduled notification whose time comes is for a moment in neither of the system's lists, the
//! scheduled ones and those on screen. A removal of what is on screen is then answered
//! [`Removal::Asked`], and the engine makes both removals once more a second later. With the app in
//! front it never gets on screen: the center's delegate knows of the removal and refuses it.

use std::num::NonZeroU32;
use std::sync::Arc;

use framebind_notice_center::{MAX_DUE_SHOW_WAIT_MS, MAX_NOTICE_WAIT_MS, Notices};
use framebind_plugin_notifications::platform::{
    LatePost, MAX_SURFACE_CALL_MS, NoticeSurface, OnAccess, PostAnswer, PostedNotification,
    Removal, SurfaceError, SystemAbilities, TapSink,
};
use framebind_plugin_notifications::{NotificationId, PermissionState};

use crate::notice::{NotificationsOwner, access, error, notice_of, post_answer, removal, slot};

/// What is left of the engine's time at the least, after a removal and a show that both took as
/// long as they may.
const SPARE_MS: u32 = 500;

// A show first removes what its id has scheduled, in the same call of the engine's.
const _: () = assert!(MAX_NOTICE_WAIT_MS + MAX_DUE_SHOW_WAIT_MS + SPARE_MS <= MAX_SURFACE_CALL_MS);

pub(crate) struct AppleSurface {
    notices: Notices,
}

impl AppleSurface {
    /// `owner` tells `taps` of each tap from now on. The center's delegate is set where the app has
    /// none: at once on the main thread, so that the half hears of the tap which starts the app
    /// when it is made there before the launch ends.
    pub(crate) fn new(
        notices: Notices,
        owner: &Arc<NotificationsOwner>,
        taps: TapSink,
    ) -> AppleSurface {
        owner.tell_taps_to(taps);
        notices.claim_delegate(Box::new(|_is_ours| {}));
        AppleSurface { notices }
    }
}

fn slots(ids: &[NotificationId]) -> Vec<usize> {
    ids.iter().copied().map(slot).collect()
}

impl NoticeSurface for AppleSurface {
    /// The delegate is looked at each time: the app can set its own at any moment, and then no tap
    /// is told here.
    fn abilities(&self) -> SystemAbilities {
        let mut abilities = SystemAbilities::none();
        abilities.schedules_while_closed = true;
        abilities.tells_place_of_tap = self.notices.hears_taps();
        abilities.reports_when_off = true;
        abilities.asks_permission = true;
        abilities
    }

    fn access(&self) -> Result<PermissionState, SurfaceError> {
        self.notices.authorization().map(access).map_err(error)
    }

    fn request_access(&self, on_access: OnAccess) {
        self.notices.request_authorization(Box::new(move |answer| {
            on_access(answer.map(access).map_err(error));
        }));
    }

    fn open_settings(&self) -> Result<bool, SurfaceError> {
        self.notices.open_settings().map_err(error)
    }

    /// A show of an id again raises a banner again, as on every other system.
    fn show(
        &self,
        id: NotificationId,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        let notice = notice_of(notification);
        let shown = self
            .notices
            .show(slot(id), true, &notice, move || late.landed());
        post_answer(shown)
    }

    fn schedule(
        &self,
        id: NotificationId,
        after_ms: u32,
        notification: &PostedNotification<'_>,
        late: LatePost,
    ) -> Result<PostAnswer, SurfaceError> {
        // The engine refuses a delay of 0.
        let after_ms = NonZeroU32::new(after_ms).ok_or(SurfaceError::Failed)?;
        let notice = notice_of(notification);
        let taken = self
            .notices
            .schedule(slot(id), after_ms, &notice, move || late.landed());
        post_answer(taken)
    }

    fn remove_shown(&self, ids: &[NotificationId]) -> Result<Removal, SurfaceError> {
        removal(self.notices.begin_shown_removal(&slots(ids)).finish())
    }

    fn remove_scheduled(&self, ids: &[NotificationId]) -> Result<(), SurfaceError> {
        let removed = self.notices.begin_scheduled_removal(&slots(ids)).finish();
        removal(removed).map(|_none_waits| ())
    }

    /// A show or a schedule that waits posts nothing from here on, and no tap is told.
    fn close(&self) {
        self.notices.close();
    }
}
