//! What a notification holds on Apple systems, its name, and what the answers of
//! `framebind-notice-center` mean to the engine.

use std::sync::OnceLock;

use framebind_notice_center::{
    Arrival, Authorization, Names, Notice, NoticeError, NoticeOwner, Presentation, ShowAnswer, Tap,
};
use framebind_plugin_notifications::platform::{
    PostAnswer, PostedLockScreen, PostedNotification, Removal, SurfaceError, TapSink,
};
use framebind_plugin_notifications::{
    Importance, MAX_NOTIFICATIONS, NotificationId, PermissionState,
};

/// One name for each id, the same in every version of the app: a clear reaches what an earlier run
/// left by its name.
pub(crate) const NAMES: Names =
    Names::new("dev.framebind.notifications.", MAX_NOTIFICATIONS as usize);

pub(crate) fn slot(id: NotificationId) -> usize {
    // Below `MAX_NOTIFICATIONS`, as every id is.
    id.number() as usize
}

/// Answers the center's delegate about the plugin's notifications, and passes on a tap. It holds
/// only the engine's sink, which does not keep the half alive.
#[derive(Default)]
pub(crate) struct NotificationsOwner {
    /// Set as the half is made, before the delegate is.
    taps: OnceLock<TapSink>,
}

impl NotificationsOwner {
    pub(crate) fn tell_taps_to(&self, taps: TapSink) {
        // An owner is one half's, which sets it once.
        let _ = self.taps.set(taps);
    }
}

impl NoticeOwner for NotificationsOwner {
    /// A silent one is only in the list.
    fn present(&self, arrival: Arrival) -> Presentation {
        if arrival.raises_banner {
            Presentation::ListAndBanner
        } else {
            Presentation::List
        }
    }

    /// The same: an earlier run can have scheduled it for now.
    fn present_left(&self, arrival: Arrival) -> Presentation {
        self.present(arrival)
    }

    fn plays_sound(&self) -> bool {
        true
    }

    /// Two numbers, which the sink checks. One with no place in it opens the app and tells nothing.
    fn tapped(&self, tap: Tap) {
        let id = i64::try_from(tap.slot);
        if let (Some(taps), Ok(id), Some(place)) = (self.taps.get(), id, tap.place) {
            taps.tell(id, place.into());
        }
    }
}

/// `notification`, as much as its lock screen mode lets out. A hidden one has only its title, on
/// the unlocked screen too: the user's setting decides what a locked one shows, not the app. A mode
/// this crate does not know counts as hidden.
pub(crate) fn notice_of<'a>(notification: &PostedNotification<'a>) -> Notice<'a> {
    let shows_text = matches!(
        notification.lock_screen,
        PostedLockScreen::Shown | PostedLockScreen::ShownUnlessUserHidesContent { .. }
    );
    let is_quiet = notification.channel.importance == Importance::Silent;
    let mut notice = Notice::new(notification.title);
    notice.text = notification.text.filter(|_| shows_text);
    notice.is_quiet = is_quiet;
    // An urgent one is like a normal one: the level above needs an entitlement of the app's.
    notice.has_sound = !is_quiet;
    // An id of the app's code, never a text of the user's.
    notice.thread = Some(notification.channel.id);
    notice.place = Some(notification.place.number());
    notice
}

pub(crate) fn post_answer(
    answer: Result<ShowAnswer, NoticeError>,
) -> Result<PostAnswer, SurfaceError> {
    match answer.map_err(error)? {
        ShowAnswer::Shown => Ok(PostAnswer::Taken),
        ShowAnswer::NotificationsOff => Ok(PostAnswer::NotificationsOff),
        _ => Err(SurfaceError::Failed),
    }
}

/// Anything but "it is gone" has the removal made again.
pub(crate) fn removal(
    answer: Result<framebind_notice_center::Removal, NoticeError>,
) -> Result<Removal, SurfaceError> {
    match answer.map_err(error)? {
        framebind_notice_center::Removal::Done => Ok(Removal::Done),
        _ => Ok(Removal::Asked),
    }
}

/// The system asks once: after a no, only its settings change it.
pub(crate) fn access(authorization: Authorization) -> PermissionState {
    match authorization {
        Authorization::Allowed => PermissionState::Granted,
        Authorization::NotAsked => PermissionState::Denied,
        // `Denied`, and an answer this crate does not know.
        _ => PermissionState::Blocked,
    }
}

pub(crate) fn error(error: NoticeError) -> SurfaceError {
    match error {
        NoticeError::NoCenter => SurfaceError::Unavailable,
        _ => SurfaceError::Failed,
    }
}
