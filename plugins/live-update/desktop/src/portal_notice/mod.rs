//! What the portal's notification of a live update holds: the title, the text where the lock-screen
//! mode allows it, how loud it is, and what it asks of a lock screen. It knows no bus.

use framebind_plugin_live_update::platform::{PostedContent, PostedLockScreen};
use framebind_portal::notification::{DisplayHint, Notice, Priority, plain};

#[cfg(test)]
mod tests;

/// The notification of `content`. A hidden one has the title and never the text, since the
/// desktop may show it on a locked screen all the same.
pub(crate) fn notice<'a>(content: &PostedContent<'a>, priority: Priority) -> Notice<'a> {
    let (text, display_hint) = match content.lock_screen {
        PostedLockScreen::Shown => (content.text, None),
        PostedLockScreen::ShownUnlessUserHidesContent { .. } => {
            (content.text, Some(DisplayHint::HideContentOnLockScreen))
        }
        // A mode this crate does not know is hidden too.
        _ => (None, Some(DisplayHint::HideOnLockScreen)),
    };
    let mut notice = Notice::new(plain(content.title), priority);
    notice.body = text.map(plain);
    notice.display_hint = display_hint;
    notice
}
