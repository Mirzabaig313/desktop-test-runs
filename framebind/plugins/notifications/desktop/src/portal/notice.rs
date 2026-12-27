//! What the portal's notification of a posted one holds: the title, the text where the lock-screen
//! mode allows it, how loud it is, and what it asks of a lock screen. It knows no bus.

use framebind_plugin_notifications::Importance;
use framebind_plugin_notifications::platform::{PostedLockScreen, PostedNotification};
use framebind_portal::notification::{DisplayHint, Notice, Priority, plain};

/// The portal's form of `notification`. A hidden one has the title and never the text, since the
/// desktop may show it on a locked screen all the same.
pub(super) fn notice<'a>(notification: &PostedNotification<'a>) -> Notice<'a> {
    let (text, display_hint) = match notification.lock_screen {
        PostedLockScreen::Shown => (notification.text, None),
        PostedLockScreen::ShownUnlessUserHidesContent { .. } => (
            notification.text,
            Some(DisplayHint::HideContentOnLockScreen),
        ),
        // A mode this crate does not know is hidden too.
        _ => (None, Some(DisplayHint::HideOnLockScreen)),
    };
    let priority = match notification.channel.importance {
        Importance::Silent => Priority::Low,
        Importance::Urgent => Priority::High,
        // `Normal`, and one this crate does not know.
        _ => Priority::Normal,
    };
    let mut notice = Notice::new(plain(notification.title), priority);
    notice.body = text.map(plain);
    notice.display_hint = display_hint;
    notice
}
