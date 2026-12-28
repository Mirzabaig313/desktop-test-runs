//! A live update as a notification: how much of it is posted, and what the answers of
//! `framebind-notice-center` mean to the engine.

use framebind_core::plugin::PluginError;
use framebind_notice_center::{
    Arrival, Names, Notice, NoticeError, NoticeOwner, Notices, Presentation, ShowAnswer, Tap,
};
use framebind_plugin_live_update::MAX_LIVE_UPDATES;
use framebind_plugin_live_update::platform::{
    LatePost, Outcome, PostedContent, PostedLockScreen, Removal,
};

use crate::failure::failed;

#[cfg(test)]
mod tests;

/// The names of the live updates' notifications, the same in every version of the app: an end
/// reaches what an earlier run left by its name.
pub(crate) const NAMES: Names = Names::new("dev.framebind.live_update.", MAX_LIVE_UPDATES);

/// What the center's delegate asks about a live update's notification.
pub(crate) struct LiveOwner;

impl NoticeOwner for LiveOwner {
    /// A first show raises a banner, and a later one is in the list only.
    fn present(&self, arrival: Arrival) -> Presentation {
        if arrival.raises_banner {
            Presentation::ListAndBanner
        } else {
            Presentation::List
        }
    }

    /// A tap opens the app and tells it nothing.
    fn tapped(&self, _tap: Tap) {}
}

/// `content`, as much as its lock screen mode lets out: a hidden one shows its title only. A mode
/// this crate does not know counts as hidden.
fn notice_of<'a>(content: &PostedContent<'a>) -> Notice<'a> {
    let shows_text = matches!(
        content.lock_screen,
        PostedLockScreen::Shown | PostedLockScreen::ShownUnlessUserHidesContent { .. }
    );
    let mut notice = Notice::new(content.title);
    notice.text = content.text.filter(|_| shows_text);
    notice
}

/// Posts `content` in `slot`.
pub(crate) fn show(
    notices: &Notices,
    slot: usize,
    is_first: bool,
    content: &PostedContent<'_>,
    late: LatePost,
) -> Result<Outcome, PluginError> {
    let shown = notices.show(slot, is_first, &notice_of(content), move || late.landed());
    match shown.map_err(error)? {
        ShowAnswer::Shown => Ok(Outcome::Shown),
        ShowAnswer::NotificationsOff => Ok(Outcome::NotificationsOff),
        _ => Err(failed("the notification was not posted")),
    }
}

/// What a removal's answer means. One that says anything but that the notification is gone is made
/// again.
pub(crate) fn removal(
    answer: Result<framebind_notice_center::Removal, NoticeError>,
) -> Result<Removal, PluginError> {
    match answer.map_err(error)? {
        framebind_notice_center::Removal::Done => Ok(Removal::Done),
        _ => Ok(Removal::Asked),
    }
}

/// What an app reads of a failure.
pub(crate) fn error(error: NoticeError) -> PluginError {
    match error {
        NoticeError::NoCenter => PluginError::Missing,
        NoticeError::Closing => PluginError::HostGone,
        NoticeError::NoAnswer => failed("no answer from notification services"),
        NoticeError::Removed => failed("the live update ended"),
        NoticeError::NotRemoved => failed("the notification was not removed"),
        _ => failed("the notification was not posted"),
    }
}
