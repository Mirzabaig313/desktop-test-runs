//! The request reader: each request in the layout of `plugins/live-update/wire-vectors.txt`, read
//! strictly, the twin of the writers in `wire`. Kotlin twin `LiveContentModel` (`readShow`,
//! `readEnd`, `readChannelName`, `readEmpty`).
//!
//! The texts of a request are borrowed from its payload. A `decode_` function reads the whole
//! message; a `read_` function applies the content rules after it, and answers a fault of either
//! kind as `PluginError::BadMessage`.

use std::borrow::Cow;

use framebind_core::Rgba;
use framebind_core::plugin::{DecodeError, PluginError, Reader};

use super::{PostedContent, PostedLockScreen};
use crate::validate::validate_channel_name;
use crate::{Point, Progress, Segment};

/// The encoded size of a segment and of a point: two `u32`s.
const ITEM_BYTES: usize = 8;

/// The show of a live update whose content passes every rule: its id and its content.
pub(super) fn read_show(payload: &[u8]) -> Result<(u32, PostedContent<'_>), PluginError> {
    let (id, content) = decode_show(payload).map_err(|_| PluginError::BadMessage)?;
    content.validate().map_err(|_| PluginError::BadMessage)?;
    Ok((id, content))
}

/// The id of an `end`.
pub(super) fn read_end(payload: &[u8]) -> Result<u32, PluginError> {
    decode_end(payload).map_err(|_| PluginError::BadMessage)
}

/// Checks a channel name, which no surface uses.
pub(super) fn read_channel_name(payload: &[u8]) -> Result<(), PluginError> {
    let name = decode_channel_name(payload).map_err(|_| PluginError::BadMessage)?;
    validate_channel_name(name).map_err(|_| PluginError::BadMessage)
}

/// Checks that a request with no fields has none.
pub(super) fn read_empty(payload: &[u8]) -> Result<(), PluginError> {
    decode_empty(payload).map_err(|_| PluginError::BadMessage)
}

/// A show's id and content, whose rules are not checked.
pub(crate) fn decode_show(payload: &[u8]) -> Result<(u32, PostedContent<'_>), DecodeError> {
    let mut r = Reader::new(payload);
    let id = r.u32()?;
    let content = PostedContent {
        title: r.str()?,
        text: option_text(&mut r)?,
        chip_text: option_text(&mut r)?,
        progress: Cow::Owned(progress(&mut r)?),
        countdown_ms: if r.option()? { Some(r.u32()?) } else { None },
        lock_screen: lock_screen(&mut r)?,
        stale_after_ms: r.u32()?,
    };
    r.finish()?;
    Ok((id, content))
}

pub(crate) fn decode_end(payload: &[u8]) -> Result<u32, DecodeError> {
    let mut r = Reader::new(payload);
    let id = r.u32()?;
    r.finish()?;
    Ok(id)
}

pub(crate) fn decode_channel_name(payload: &[u8]) -> Result<&str, DecodeError> {
    let mut r = Reader::new(payload);
    let name = r.str()?;
    r.finish()?;
    Ok(name)
}

pub(crate) fn decode_empty(payload: &[u8]) -> Result<(), DecodeError> {
    Reader::new(payload).finish()
}

fn option_text<'a>(r: &mut Reader<'a>) -> Result<Option<&'a str>, DecodeError> {
    Ok(if r.option()? { Some(r.str()?) } else { None })
}

fn progress(r: &mut Reader) -> Result<Progress, DecodeError> {
    Ok(match r.u8()? {
        0 => Progress::None,
        1 => Progress::Indeterminate,
        2 => Progress::Determinate {
            value: r.u32()?,
            max: r.u32()?,
        },
        3 => Progress::Journey {
            value: r.u32()?,
            segments: items(r, |length, color| Segment { length, color })?,
            points: items(r, |position, color| Point { position, color })?,
        },
        _ => return Err(DecodeError::BadTag),
    })
}

/// A list of a number and a colour each. Its count is held to the bytes left, so a forged one
/// makes no large allocation.
fn items<T>(r: &mut Reader, item: impl Fn(u32, Rgba) -> T) -> Result<Vec<T>, DecodeError> {
    (0..r.list_len(ITEM_BYTES)?)
        .map(|_| Ok(item(r.u32()?, color(r.u32()?))))
        .collect()
}

/// `0xRRGGBBAA`, red in the high byte.
fn color(value: u32) -> Rgba {
    let [red, green, blue, alpha] = value.to_be_bytes();
    Rgba(red, green, blue, alpha)
}

fn lock_screen<'a>(r: &mut Reader<'a>) -> Result<PostedLockScreen<'a>, DecodeError> {
    Ok(match r.u8()? {
        0 => PostedLockScreen::Hidden,
        1 => PostedLockScreen::ShownUnlessUserHidesContent {
            public_title: option_text(r)?,
        },
        2 => PostedLockScreen::Shown,
        _ => return Err(DecodeError::BadTag),
    })
}
