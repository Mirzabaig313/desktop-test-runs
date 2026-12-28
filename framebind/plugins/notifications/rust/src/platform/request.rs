//! Reads the requests strictly, as hostile input: any crate of an app can write to the channel. The
//! texts are borrowed from the payload.

use framebind_core::plugin::{DecodeError, PluginError, Reader};

use crate::limits::MAX_SCHEDULE_AHEAD_MS;
use crate::posted::{PostedChannel, PostedLockScreen, PostedNotification};
use crate::{ContentError, Importance, NotificationId, Place, wire};

/// Why a request is refused, for the tests. The app reads every one as `PluginError::BadMessage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    BadMessage,
    BadId,
    BadDelay,
    Content(ContentError),
}

impl From<DecodeError> for Refusal {
    fn from(_: DecodeError) -> Refusal {
        Refusal::BadMessage
    }
}

impl From<Refusal> for PluginError {
    fn from(_: Refusal) -> PluginError {
        PluginError::BadMessage
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Post<'a> {
    pub(crate) id: NotificationId,
    pub(crate) after_ms: Option<u32>,
    pub(crate) notification: PostedNotification<'a>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct UncheckedPost<'a> {
    pub(crate) number: u32,
    pub(crate) after_ms: Option<u32>,
    pub(crate) notification: PostedNotification<'a>,
}

pub(crate) fn read_show(payload: &[u8]) -> Result<Post<'_>, Refusal> {
    decode_show(payload)?.check()
}

pub(crate) fn read_schedule(payload: &[u8]) -> Result<Post<'_>, Refusal> {
    decode_schedule(payload)?.check()
}

pub(crate) fn read_remove(payload: &[u8]) -> Result<NotificationId, Refusal> {
    let mut r = Reader::new(payload);
    let number = r.u32()?;
    r.finish()?;
    NotificationId::try_new(number).ok_or(Refusal::BadId)
}

pub(crate) fn read_empty(payload: &[u8]) -> Result<(), Refusal> {
    Ok(Reader::new(payload).finish()?)
}

pub(crate) fn decode_show(payload: &[u8]) -> Result<UncheckedPost<'_>, DecodeError> {
    decode_post(payload, |_| Ok(None))
}

pub(crate) fn decode_schedule(payload: &[u8]) -> Result<UncheckedPost<'_>, DecodeError> {
    decode_post(payload, |r| r.u32().map(Some))
}

/// The version comes first: what follows another one has an unknown layout.
fn decode_post<'a>(
    payload: &'a [u8],
    after_ms: impl FnOnce(&mut Reader<'a>) -> Result<Option<u32>, DecodeError>,
) -> Result<UncheckedPost<'a>, DecodeError> {
    let mut r = Reader::new(payload);
    if r.u8()? != wire::VERSION {
        return Err(DecodeError::BadTag);
    }
    let post = UncheckedPost {
        number: r.u32()?,
        after_ms: after_ms(&mut r)?,
        notification: read_notification(&mut r)?,
    };
    r.finish()?;
    Ok(post)
}

impl<'a> UncheckedPost<'a> {
    /// The numbers first, then the rules of the texts.
    fn check(self) -> Result<Post<'a>, Refusal> {
        let id = NotificationId::try_new(self.number).ok_or(Refusal::BadId)?;
        let is_in_range = |ms| (1..=MAX_SCHEDULE_AHEAD_MS).contains(&ms);
        if !self.after_ms.is_none_or(is_in_range) {
            return Err(Refusal::BadDelay);
        }
        self.notification.validate().map_err(Refusal::Content)?;
        Ok(Post {
            id,
            after_ms: self.after_ms,
            notification: self.notification,
        })
    }
}

fn read_notification<'a>(r: &mut Reader<'a>) -> Result<PostedNotification<'a>, DecodeError> {
    Ok(PostedNotification {
        channel: PostedChannel {
            id: r.str()?,
            name: read_option(r)?,
            importance: match r.u8()? {
                0 => Importance::Silent,
                1 => Importance::Normal,
                2 => Importance::Urgent,
                _ => return Err(DecodeError::BadTag),
            },
        },
        title: r.str()?,
        text: read_option(r)?,
        place: Place::new(r.u32()?),
        lock_screen: match r.u8()? {
            0 => PostedLockScreen::Hidden,
            1 => PostedLockScreen::ShownUnlessUserHidesContent {
                public_title: read_option(r)?,
            },
            2 => PostedLockScreen::Shown,
            _ => return Err(DecodeError::BadTag),
        },
    })
}

fn read_option<'a>(r: &mut Reader<'a>) -> Result<Option<&'a str>, DecodeError> {
    Ok(if r.option()? { Some(r.str()?) } else { None })
}
