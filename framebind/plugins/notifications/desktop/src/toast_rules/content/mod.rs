//! What a toast holds, its name, and the time of a scheduled one.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use framebind_core::plugin::Zeroizing;
use framebind_plugin_notifications::platform::{PostedLockScreen, PostedNotification};
use framebind_plugin_notifications::{Importance, NotificationId};

use super::launch::launch_text;

/// The group of every toast of the plugin. Another one would no longer reach what an earlier
/// version of the app left. Windows takes 64 characters from its version 1703 on.
pub(crate) const GROUP: &str = "framebind.notifications";

/// The least time ahead that a toast is scheduled for: Windows refuses a time that has passed, and
/// the call itself takes a moment.
pub(crate) const MIN_SCHEDULE_AHEAD_MS: u32 = 1_000;

/// From 1601, where Windows' clock starts, to 1970.
const EPOCH_GAP: Duration = Duration::from_secs(11_644_473_600);

/// The unit of Windows' clock.
const TICK_NANOS: u128 = 100;

/// The character in front of a text that Windows would else not take as text: the zero width
/// non-joiner. It shows nothing, and is none of those that a text may not hold.
const TEXT_MARK: char = '\u{200C}';

/// The start of a text that names one in the program's resources.
const RESOURCE: &str = "ms-resource";

/// A text as Windows gets it. A changed copy is wiped as this drops. It has no `Debug`.
pub(crate) enum PlainText<'a> {
    Same(&'a str),
    Marked(Zeroizing<String>),
}

impl PlainText<'_> {
    pub(crate) fn as_str(&self) -> &str {
        match self {
            PlainText::Same(text) => text,
            PlainText::Marked(text) => text,
        }
    }
}

/// `text` for a toast. Windows can look up one that starts with `ms-resource`, and take one that is
/// wholly in braces for the name of a value, in place of showing it. Those get [`TEXT_MARK`] in front.
pub(crate) fn plain(text: &str) -> PlainText<'_> {
    let inner = text.trim();
    let start = inner.get(..RESOURCE.len());
    let is_resource = start.is_some_and(|start| start.eq_ignore_ascii_case(RESOURCE));
    let is_in_braces = inner.starts_with('{') && inner.ends_with('}');
    if !is_resource && !is_in_braces {
        return PlainText::Same(text);
    }
    let mut marked = Zeroizing::new(String::with_capacity(TEXT_MARK.len_utf8() + text.len()));
    marked.push(TEXT_MARK);
    marked.push_str(text);
    PlainText::Marked(marked)
}

/// What Windows is told of one notification. The texts are borrowed from the call, which is wiped,
/// and go into the toast as text nodes. It has no `Debug`, so nothing can print them.
pub(crate) struct Toast<'a> {
    pub(crate) id: NotificationId,
    pub(crate) title: PlainText<'a>,
    pub(crate) text: Option<PlainText<'a>>,
    /// It goes to the notification center with no banner.
    pub(crate) is_silent: bool,
    /// What a tap brings back: the id and the place.
    pub(crate) launch: String,
}

/// The toast of `notification`. A hidden one has the title and never the text, since Windows may
/// show it on a locked screen all the same.
pub(crate) fn toast<'a>(id: NotificationId, notification: &PostedNotification<'a>) -> Toast<'a> {
    let text = match notification.lock_screen {
        PostedLockScreen::Shown | PostedLockScreen::ShownUnlessUserHidesContent { .. } => {
            notification.text
        }
        // A mode this crate does not know is hidden too.
        _ => None,
    };
    Toast {
        id,
        title: plain(notification.title),
        text: text.map(plain),
        is_silent: notification.channel.importance == Importance::Silent,
        launch: launch_text(id, notification.place),
    }
}

/// The toast's name in [`GROUP`]: the id's number.
pub(crate) fn tag(id: NotificationId) -> String {
    id.number().to_string()
}

/// The id whose toast has this name; `None` for one that is not the plugin's.
pub(crate) fn id_of(group: &str, tag: &str) -> Option<NotificationId> {
    if group != GROUP {
        return None;
    }
    let id = tag.parse().ok().and_then(NotificationId::try_new)?;
    // `07` and `+7` are numbers too.
    (self::tag(id) == tag).then_some(id)
}

/// The time `after_ms` from `now` on Windows' clock, at least [`MIN_SCHEDULE_AHEAD_MS`] ahead;
/// `None` for a clock that is set before 1970 or past the end of Windows' time.
pub(crate) fn delivery_time(now: SystemTime, after_ms: u32) -> Option<i64> {
    let ahead = Duration::from_millis(after_ms.max(MIN_SCHEDULE_AHEAD_MS).into());
    let since_1970 = now.duration_since(UNIX_EPOCH).ok()?;
    let since_1601 = since_1970.checked_add(EPOCH_GAP)?.checked_add(ahead)?;
    i64::try_from(since_1601.as_nanos() / TICK_NANOS).ok()
}

/// The moment of `delivery`, a time on Windows' clock, where that clock says `wall` now. One that is
/// too far off for a moment is `now`.
pub(crate) fn due_at(delivery: i64, wall: SystemTime, now: Instant) -> Instant {
    let since_1601 = wall.duration_since(UNIX_EPOCH).unwrap_or_default() + EPOCH_GAP;
    let ticks = i64::try_from(since_1601.as_nanos() / TICK_NANOS).unwrap_or(i64::MAX);
    let left = Duration::from_micros(delivery.abs_diff(ticks) / 10);
    let due = if delivery >= ticks {
        now.checked_add(left)
    } else {
        now.checked_sub(left)
    };
    due.unwrap_or(now)
}

#[cfg(test)]
mod tests;
