//! Android's image decoder: the NDK's `AImageDecoder`, called straight from Rust.
//!
//! The decode's steps are here, over [`DecoderCalls`], the few calls they make of the platform,
//! so the build machine tests their order and every refusal against a scripted platform.
//! `plan.rs` holds the checks and the arithmetic; `platform.rs`, which only Android builds,
//! holds the calls into the NDK and every `unsafe` block.
//!
//! One decode runs on the calling thread (a pool thread of the image cache) with a platform
//! decoder of its own, deleted before the call returns, on every path. The pixel buffer is
//! made once the header, the size and the stride have passed their checks, and is wiped as it
//! drops on every refusal. What the platform allocates for itself is not wiped.

use framebind_core::image::{DecodeAsk, DecodedImage, ImageError, ImageHeader, Zeroizing};
use framebind_core::plugin::CancelToken;

use plan::{INVALID_SCALE, Plan, Rows, Sides, check_option, check_result, failure};

pub(crate) mod plan;
#[cfg(target_os = "android")]
mod platform;
#[cfg(test)]
mod tests;

#[cfg(target_os = "android")]
pub(crate) use platform::AndroidDecoder;

/// The platform's calls one decode makes. A code is one of `AImageDecoder`'s result codes
/// (`plan`), and no other number an implementation answers is trusted.
trait DecoderCalls {
    /// An open decoder, which reads the encoded bytes it was made over.
    type Handle<'a>;

    /// Opens a decoder over `encoded`, or answers the failure's code, with nothing to delete.
    fn create<'a>(&self, encoded: &'a [u8]) -> Result<Self::Handle<'a>, i32>;

    /// Ends `handle`.
    fn delete(&self, handle: Self::Handle<'_>);

    /// The picture's upright width and height.
    fn sides(&self, handle: &Self::Handle<'_>) -> (i32, i32);

    /// The picture's alpha flags.
    fn alpha_flags(&self, handle: &Self::Handle<'_>) -> i32;

    /// Asks for `RGBA_8888` pixels.
    fn set_rgba_8888(&self, handle: &mut Self::Handle<'_>) -> i32;

    /// Asks for sRGB colours.
    fn set_srgb(&self, handle: &mut Self::Handle<'_>) -> i32;

    /// The width and height the decoder reaches most cheaply by reading one px in `sample`.
    fn sampled_size(&self, handle: &Self::Handle<'_>, sample: i32) -> Result<(i32, i32), i32>;

    /// Asks for a picture of `width` by `height` px.
    fn set_target_size(&self, handle: &mut Self::Handle<'_>, width: i32, height: i32) -> i32;

    /// The fewest bytes from one row to the next, for the options set so far.
    fn minimum_stride(&self, handle: &mut Self::Handle<'_>) -> usize;

    /// Decodes into `pixels`, whose rows are `stride` bytes apart.
    fn decode(&self, handle: &mut Self::Handle<'_>, pixels: &mut [u8], stride: usize) -> i32;
}

/// `ImageDecoder::header`: the create and the header's checks alone.
fn picture_header<C: DecoderCalls>(
    calls: &C,
    encoded: &[u8],
    cancel: &CancelToken,
) -> Result<ImageHeader, ImageError> {
    with_decoder(calls, encoded, cancel, |_, source| Ok(source))
}

/// `ImageDecoder::decode`: one picture at most at `ask`'s sides, in premultiplied sRGB
/// `RGBA_8888`. Premultiplied is the platform's default, which no call here changes.
fn decode_picture<C: DecoderCalls>(
    calls: &C,
    encoded: &[u8],
    ask: DecodeAsk,
    cancel: &CancelToken,
) -> Result<DecodedImage, ImageError> {
    with_decoder(calls, encoded, cancel, |handle, source| {
        let opaque = calls.alpha_flags(handle) == plan::ALPHA_OPAQUE;
        check_option(calls.set_rgba_8888(handle))?;
        check_option(calls.set_srgb(handle))?;
        let sides = set_size(calls, handle, &Plan::new(source, ask))?;
        let rows = Rows::new(sides, calls.minimum_stride(handle))?;
        check_cancel(cancel)?;
        // `Zeroizing` from the moment it is made, not at the hand-off: a failed decode or a
        // cancel returns before `DecodedImage::new`, and the buffer must still drop wiped.
        let mut pixels = Zeroizing::new(vec![0; rows.len()]);
        check_result(calls.decode(handle, &mut pixels, rows.stride()))?;
        check_cancel(cancel)?;
        DecodedImage::new(sides.width_px(), sides.height_px(), opaque, pixels)
    })
}

/// Opens a decoder over `encoded`, checks its header and runs `body` with both. The decoder is
/// deleted when this returns or unwinds, whatever `body` did.
fn with_decoder<C: DecoderCalls, T>(
    calls: &C,
    encoded: &[u8],
    cancel: &CancelToken,
    body: impl FnOnce(&mut C::Handle<'_>, ImageHeader) -> Result<T, ImageError>,
) -> Result<T, ImageError> {
    check_cancel(cancel)?;
    if encoded.is_empty() {
        return Err(ImageError::Malformed);
    }
    let handle = calls.create(encoded).map_err(failure)?;
    let mut opened = DeleteOnDrop {
        calls,
        handle: Some(handle),
    };
    let handle = opened.handle.as_mut().expect("just opened");
    check_cancel(cancel)?;
    let source = plan::read_header(calls.sides(handle))?;
    check_cancel(cancel)?;
    body(handle, source)
}

/// An open decoder, deleted once when this drops.
struct DeleteOnDrop<'c, 'a, C: DecoderCalls> {
    calls: &'c C,
    /// `Some` until the drop.
    handle: Option<C::Handle<'a>>,
}

impl<C: DecoderCalls> Drop for DeleteOnDrop<'_, '_, C> {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.calls.delete(handle);
        }
    }
}

/// Sets the size `plan` picks and answers it: the platform's sampled size when that is close
/// to the target, which costs no scaling, otherwise the target. A target the platform refuses
/// as a scale is replaced once by the sampled size, however far from it.
fn set_size<C: DecoderCalls>(
    calls: &C,
    handle: &mut C::Handle<'_>,
    plan: &Plan,
) -> Result<Sides, ImageError> {
    let target = plan.target();
    if !plan.scales() {
        return Ok(target);
    }
    let answer = calls
        .sampled_size(handle, plan.sample())
        .map_err(|_| ImageError::Platform)?;
    let sampled = plan.allowed(answer);
    let close = sampled.filter(|&sampled| plan.is_close(sampled));
    let first = close.unwrap_or(target);
    let code = set_target(calls, handle, first);
    if code != INVALID_SCALE {
        return check_option(code).map(|()| first);
    }
    let second = sampled
        .filter(|&sampled| sampled != first)
        .ok_or(ImageError::Unsupported)?;
    match set_target(calls, handle, second) {
        INVALID_SCALE => Err(ImageError::Unsupported),
        code => check_option(code).map(|()| second),
    }
}

/// `set_target_size` of `sides`, which are within `MAX_IMAGE_SIDE_PX` and so fit an `i32`.
fn set_target<C: DecoderCalls>(calls: &C, handle: &mut C::Handle<'_>, sides: Sides) -> i32 {
    calls.set_target_size(handle, sides.width_px() as i32, sides.height_px() as i32)
}

fn check_cancel(cancel: &CancelToken) -> Result<(), ImageError> {
    if cancel.is_cancelled() {
        return Err(ImageError::Cancelled);
    }
    Ok(())
}
