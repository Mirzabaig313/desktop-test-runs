//! The messages between this crate and the platform half: the requests this crate writes and the
//! replies it reads, in the layouts of `plugins/live-update/wire-vectors.txt`.

use framebind_core::Rgba;
use framebind_core::plugin::{DecodeError, PluginError, Reader, Writer};

use crate::platform::{PostedContent, PostedLockScreen};
use crate::status::{Access, Promotion, PromotionAccess};
use crate::{LiveContent, Progress};

/// The method that asks what the platform allows; no payload.
pub const ACCESS: u32 = 1;
/// The method that asks the user for the permission to post notifications; no payload.
pub const REQUEST_NOTIFICATIONS: u32 = 2;
/// The method that opens the system's page for live updates; no payload.
pub const OPEN_PROMOTION_SETTINGS: u32 = 3;
/// The method that names the notification channel; the payload is the name.
pub const SET_CHANNEL_NAME: u32 = 4;
/// The method that starts or updates a live update; the payload is its id and its content.
pub const SHOW: u32 = 5;
/// The method that ends one live update; the payload is its id.
pub const END: u32 = 6;
/// The method that ends every live update; no payload.
pub const END_ALL: u32 = 7;

/// What a show's answer says about the live update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    /// It is on screen.
    Shown,
    /// The app may not post notifications, or the platform shows none for it.
    NotificationsOff,
    /// The user turned off the plugin's notification channel, which only Android has.
    ChannelOff,
    /// What an earlier show posted is gone, by the user or the system, and was not posted again.
    Removed,
}

/// The answer to a show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShowReply {
    /// What became of the post.
    pub outcome: Outcome,
    /// What the platform says about promotion; see [`Promotion`].
    pub promotion: Promotion,
}

/// A show of live update `id`, as the platform half reads it. The writer is sensitive and
/// unfinished, so it wipes itself when it drops or grows; the caller finishes it only as the
/// payload of a call, whose sensitive channel wipes the bytes once delivered.
///
/// `content` has passed `LiveContent::validate`.
pub(crate) fn show(id: u32, content: &LiveContent) -> Writer {
    show_borrowed(id, &content.borrowed())
}

/// [`show`], of content whose texts are borrowed.
pub(crate) fn show_borrowed(id: u32, content: &PostedContent<'_>) -> Writer {
    let mut w = Writer::sensitive();
    w.u32(id).str(content.title);
    option_text(&mut w, content.text);
    option_text(&mut w, content.chip_text);
    progress(&mut w, &content.progress);
    match content.countdown_ms {
        None => w.none(),
        Some(ms) => w.some().u32(ms),
    };
    lock_screen(&mut w, content.lock_screen);
    w.u32(content.stale_after_ms);
    w
}

fn option_text(w: &mut Writer, text: Option<&str>) {
    match text {
        None => w.none(),
        Some(text) => w.some().str(text),
    };
}

fn progress(w: &mut Writer, progress: &Progress) {
    match progress {
        Progress::None => {
            w.u8(0);
        }
        Progress::Indeterminate => {
            w.u8(1);
        }
        Progress::Determinate { value, max } => {
            w.u8(2).u32(*value).u32(*max);
        }
        Progress::Journey {
            value,
            segments,
            points,
        } => {
            w.u8(3).u32(*value).list_len(list_len(segments.len()));
            for segment in segments {
                w.u32(segment.length).u32(color(segment.color));
            }
            w.list_len(list_len(points.len()));
            for point in points {
                w.u32(point.position).u32(color(point.color));
            }
        }
    }
}

/// A list's length: at most `MAX_SEGMENTS`, checked before the content is encoded.
fn list_len(len: usize) -> u32 {
    u32::try_from(len).expect("a journey's lists are short, checked by validate")
}

/// `0xRRGGBBAA`, red in the high byte.
fn color(color: Rgba) -> u32 {
    u32::from_be_bytes([color.0, color.1, color.2, color.3])
}

fn lock_screen(w: &mut Writer, lock_screen: PostedLockScreen<'_>) {
    match lock_screen {
        PostedLockScreen::Hidden => {
            w.u8(0);
        }
        PostedLockScreen::ShownUnlessUserHidesContent { public_title } => {
            w.u8(1);
            option_text(w, public_title);
        }
        PostedLockScreen::Shown => {
            w.u8(2);
        }
    }
}

/// An end of live update `id`.
pub(crate) fn end(id: u32) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(id);
    w.finish()
}

/// The channel name to show the user, as the platform half reads it.
pub(crate) fn channel_name(name: &str) -> Writer {
    let mut w = Writer::sensitive();
    w.str(name);
    w
}

/// The reply of `access` and `request_notifications`. An unknown promotion value is refused.
pub(crate) fn access_reply(bytes: &[u8]) -> Result<Access, PluginError> {
    let mut r = Reader::new(bytes);
    let notifications = r.bool().map_err(bad)?;
    let promotion = match r.u8().map_err(bad)? {
        0 => PromotionAccess::Allowed,
        1 => PromotionAccess::NotAllowed,
        2 => PromotionAccess::Unsupported,
        _ => return Err(PluginError::BadMessage),
    };
    let platform_level = r.u32().map_err(bad)?;
    r.finish().map_err(bad)?;
    Ok(Access {
        notifications,
        promotion,
        platform_level,
    })
}

/// The reply of `open_promotion_settings`.
pub(crate) fn opened_reply(bytes: &[u8]) -> Result<bool, PluginError> {
    let mut r = Reader::new(bytes);
    let opened = r.bool().map_err(bad)?;
    r.finish().map_err(bad)?;
    Ok(opened)
}

/// The reply of a show. An unknown outcome or promotion value is refused.
pub(crate) fn show_reply(bytes: &[u8]) -> Result<ShowReply, PluginError> {
    let mut r = Reader::new(bytes);
    let outcome = match r.u8().map_err(bad)? {
        0 => Outcome::Shown,
        1 => Outcome::NotificationsOff,
        2 => Outcome::ChannelOff,
        3 => Outcome::Removed,
        _ => return Err(PluginError::BadMessage),
    };
    let promotion = match r.u8().map_err(bad)? {
        0 => Promotion::Promoted,
        1 => Promotion::Requested,
        2 => Promotion::NotAllowed,
        3 => Promotion::Unsupported,
        _ => return Err(PluginError::BadMessage),
    };
    r.finish().map_err(bad)?;
    Ok(ShowReply { outcome, promotion })
}

/// Every decode failure is a bad message; the error names no byte.
fn bad(_: DecodeError) -> PluginError {
    PluginError::BadMessage
}
