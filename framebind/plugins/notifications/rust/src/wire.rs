//! The messages between this crate and the platform half: the requests this crate writes, and the
//! replies and the event it reads, in the layouts of `plugins/notifications/wire-vectors.txt`.

use framebind_core::plugin::{DecodeError, PermissionState, PluginError, Reader, Writer};

use crate::Abilities;
use crate::error::NotificationError;
use crate::id::{NotificationId, Place, Tap};
use crate::notification::Importance;
use crate::posted::{PostedLockScreen, PostedNotification};

/// The version of the messages that can grow, which is their first byte: a show, a schedule, the
/// reply of the abilities and a tap. A change of one of these layouts takes the next number. A
/// message with another number is refused.
pub(crate) const VERSION: u8 = 1;

/// The method that shows a notification: an id and a notification.
pub const SHOW: u32 = 1;
/// The method that schedules one: an id, a delay and a notification.
pub const SCHEDULE: u32 = 2;
/// The method that removes what one id has on screen and scheduled: an id.
pub const REMOVE: u32 = 3;
/// The method that removes everything of the plugin's; no payload.
pub const CLEAR: u32 = 4;
/// The method that asks whether the app may post; no payload.
pub const ACCESS: u32 = 5;
/// The method that asks the user; no payload.
pub const REQUEST_ACCESS: u32 = 6;
/// The method that opens the system's settings for the app's notifications; no payload.
pub const OPEN_SETTINGS: u32 = 7;
/// The method that asks what the system can do; no payload.
pub const ABILITIES: u32 = 8;

/// The event of a tap: an id and a place.
pub const TAPPED: u32 = 1;

/// A show. The writer is sensitive and unfinished, so it wipes itself when it drops or grows; the
/// caller finishes it only as the payload of a call, whose sensitive channel wipes the bytes once
/// delivered.
///
/// `notification` has passed `validate`.
pub(crate) fn show(id: NotificationId, notification: &PostedNotification<'_>) -> Writer {
    let mut w = Writer::sensitive();
    w.u8(VERSION).u32(id.number());
    write_notification(&mut w, notification);
    w
}

/// A schedule, whose delay is in range too. As [`show`].
pub(crate) fn schedule(
    id: NotificationId,
    after_ms: u32,
    notification: &PostedNotification<'_>,
) -> Writer {
    let mut w = Writer::sensitive();
    w.u8(VERSION).u32(id.number()).u32(after_ms);
    write_notification(&mut w, notification);
    w
}

/// A remove.
pub(crate) fn remove(id: NotificationId) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(id.number());
    w.finish()
}

fn write_notification(w: &mut Writer, notification: &PostedNotification<'_>) {
    w.str(notification.channel.id);
    write_option(w, notification.channel.name);
    w.u8(match notification.channel.importance {
        Importance::Silent => 0,
        Importance::Normal => 1,
        Importance::Urgent => 2,
    });
    w.str(notification.title);
    write_option(w, notification.text);
    w.u32(notification.place.number());
    match notification.lock_screen {
        PostedLockScreen::Hidden => {
            w.u8(0);
        }
        PostedLockScreen::ShownUnlessUserHidesContent { public_title } => {
            w.u8(1);
            write_option(w, public_title);
        }
        PostedLockScreen::Shown => {
            w.u8(2);
        }
    }
}

fn write_option(w: &mut Writer, text: Option<&str>) {
    match text {
        None => w.none(),
        Some(text) => w.some().str(text),
    };
}

/// The reply of a show: posted, or why not.
pub(crate) fn show_reply(bytes: &[u8]) -> Result<(), NotificationError> {
    match one_byte(bytes)? {
        0 => Ok(()),
        1 => Err(NotificationError::NotificationsOff),
        2 => Err(NotificationError::ChannelOff),
        _ => Err(PluginError::BadMessage.into()),
    }
}

/// The reply of a schedule: a show's, and one more for a system that schedules nothing.
pub(crate) fn schedule_reply(bytes: &[u8]) -> Result<(), NotificationError> {
    match one_byte(bytes)? {
        3 => Err(NotificationError::NotOnThisSystem),
        _ => show_reply(bytes),
    }
}

/// The reply of a remove and of a clear, which holds nothing.
pub(crate) fn empty_reply(bytes: &[u8]) -> Result<(), NotificationError> {
    Reader::new(bytes).finish().map_err(bad)?;
    Ok(())
}

/// The reply of an access and of a request for it.
pub(crate) fn access_reply(bytes: &[u8]) -> Result<PermissionState, NotificationError> {
    Ok(PermissionState::from_wire(one_byte(bytes)?)?)
}

/// The reply of an open of the settings: whether there is such a page.
pub(crate) fn opened_reply(bytes: &[u8]) -> Result<bool, NotificationError> {
    let mut r = Reader::new(bytes);
    let opened = r.bool().map_err(bad)?;
    r.finish().map_err(bad)?;
    Ok(opened)
}

/// The reply of an ask for the abilities: the version, then one flag for each field, in the order
/// of the struct.
pub(crate) fn abilities_reply(bytes: &[u8]) -> Result<Abilities, NotificationError> {
    let mut r = Reader::new(bytes);
    if r.u8().map_err(bad)? != VERSION {
        return Err(PluginError::BadMessage.into());
    }
    let abilities = Abilities {
        hides_on_lock_screen: r.bool().map_err(bad)?,
        schedules_while_closed: r.bool().map_err(bad)?,
        tells_place_of_tap: r.bool().map_err(bad)?,
        reports_when_off: r.bool().map_err(bad)?,
        asks_permission: r.bool().map_err(bad)?,
    };
    r.finish().map_err(bad)?;
    Ok(abilities)
}

/// The payload of [`TAPPED`]: the version, then two numbers, the first one an id. Anything else is
/// no tap.
pub(crate) fn tap(bytes: &[u8]) -> Option<Tap> {
    let mut r = Reader::new(bytes);
    if r.u8().ok()? != VERSION {
        return None;
    }
    let id = NotificationId::try_new(r.u32().ok()?)?;
    let place = Place::new(r.u32().ok()?);
    r.finish().ok()?;
    Some(Tap::new(id, place))
}

fn one_byte(bytes: &[u8]) -> Result<u8, PluginError> {
    let mut r = Reader::new(bytes);
    let byte = r.u8().map_err(bad)?;
    r.finish().map_err(bad)?;
    Ok(byte)
}

/// Every decode failure is a bad message; the error names no byte.
fn bad(_: DecodeError) -> PluginError {
    PluginError::BadMessage
}
