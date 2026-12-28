//! The launch text of a toast, which Windows gives back for a tap: `1;<id>;<place>`, with nothing
//! of the notification's text.
//!
//! **Any program of the user can send one,** so only what [`launch_text`] writes is accepted.

use framebind_plugin_notifications::{NotificationId, Place};

/// How much of a text is looked at, in UTF-16 units: of a longer one a unit more is taken, and the
/// rest is not read. The longest text that is written has 15, so a text that is cut is refused.
pub(crate) const MAX_LAUNCH_UNITS: usize = 32;

/// A toast outlives its app, so a later version can meet an older one's text.
const VERSION: &str = "1";

pub(crate) fn launch_text(id: NotificationId, place: Place) -> String {
    format!("{VERSION};{};{}", id.number(), place.number())
}

/// `None` for a text that is not whole or whose id is none.
pub(crate) fn read_launch(units: &[u16]) -> Option<(NotificationId, Place)> {
    let text = String::from_utf16(units).ok()?;
    let mut parts = text.split(';');
    if parts.next() != Some(VERSION) {
        return None;
    }
    let id = NotificationId::try_new(number(parts.next()?)?)?;
    let place = Place::new(number(parts.next()?)?);
    parts.next().is_none().then_some((id, place))
}

/// Only as it is written: with no sign, no space and no zero ahead.
fn number(text: &str) -> Option<u32> {
    let number: u32 = text.parse().ok()?;
    (number.to_string() == text).then_some(number)
}

#[cfg(test)]
mod tests;
