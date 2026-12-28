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

/// The names of the plugin's notifications, one for each id, the same in every version of the app:
/// a clear reaches what an earlier run left by its name.
pub(crate) const NAMES: Names =
    Names::new("dev.framebind.notifications.", MAX_NOTIFICATIONS as usize);

/// The slot of a notification's name.
pub(crate) fn slot(id: NotificationId) -> usize {
    // Below `MAX_NOTIFICATIONS`, as every id is.
    id.number() as usize
}

/// What the center's delegate asks about the plugin's notifications, and where it tells of a tap.
/// It holds the engine's sink alone, and nothing that keeps the half alive.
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
    /// A silent one is in the list only.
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

/// `notification`, as much as its lock screen mode lets out: a hidden one has its title only, on
/// the unlocked screen too, since the user's setting and not the app decides what a locked one
/// shows. A mode this crate does not know counts as hidden.
pub(crate) fn notice_of<'a>(notification: &PostedNotification<'a>) -> Notice<'a> {
    let shows_text = matches!(
        notification.lock_screen,
        PostedLockScreen::Shown | PostedLockScreen::ShownUnlessUserHidesContent { .. }
    );
    let is_quiet = notification.channel.importance == Importance::Silent;
    let mut notice = Notice::new(notification.title);
    notice.text = notification.text.filter(|_| shows_text);
    notice.is_quiet = is_quiet;
    // An urgent one is as a normal one: the level above needs an entitlement of the app's.
    notice.has_sound = !is_quiet;
    // An id of the app's code, never a text of the user's.
    notice.thread = Some(notification.channel.id);
    notice.place = Some(notification.place.number());
    notice
}

/// What became of a post.
pub(crate) fn post_answer(
    answer: Result<ShowAnswer, NoticeError>,
) -> Result<PostAnswer, SurfaceError> {
    match answer.map_err(error)? {
        ShowAnswer::Shown => Ok(PostAnswer::Taken),
        ShowAnswer::NotificationsOff => Ok(PostAnswer::NotificationsOff),
        _ => Err(SurfaceError::Failed),
    }
}

/// What a removal's answer means. One that says anything but that the notification is gone is made
/// again.
pub(crate) fn removal(
    answer: Result<framebind_notice_center::Removal, NoticeError>,
) -> Result<Removal, SurfaceError> {
    match answer.map_err(error)? {
        framebind_notice_center::Removal::Done => Ok(Removal::Done),
        _ => Ok(Removal::Asked),
    }
}

/// What the user allows. The system asks once: after a no, only its settings change it.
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
