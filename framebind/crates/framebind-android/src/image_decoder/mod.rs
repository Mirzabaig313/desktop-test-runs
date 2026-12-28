//! Android's image decoder, over the NDK's `AImageDecoder`.
//!
//! The steps of a decode are here, over [`DecoderCalls`], so that tests run them against a scripted
//! platform. `plan.rs` has the checks and the arithmetic, `platform.rs` the NDK calls.
//!
//! A decode runs on the calling thread, a pool thread of the image cache, with a decoder of its
//! own. The pixel buffer is wiped on every refusal. What the platform allocates for itself is not.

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

/// The platform calls of one decode. A code is one of `AImageDecoder`'s result codes. No other
/// number is trusted.
trait DecoderCalls {
    /// An open decoder, which reads the bytes it was made over.
    type Handle<'a>;

    fn create<'a>(&self, encoded: &'a [u8]) -> Result<Self::Handle<'a>, i32>;

    fn delete(&self, handle: Self::Handle<'_>);

    /// The upright width and height.
    fn sides(&self, handle: &Self::Handle<'_>) -> (i32, i32);

    fn alpha_flags(&self, handle: &Self::Handle<'_>) -> i32;

    fn set_rgba_8888(&self, handle: &mut Self::Handle<'_>) -> i32;

    fn set_srgb(&self, handle: &mut Self::Handle<'_>) -> i32;

    /// The size the decoder reaches most cheaply by reading one px in `sample`.
    fn sampled_size(&self, handle: &Self::Handle<'_>, sample: i32) -> Result<(i32, i32), i32>;

    fn set_target_size(&self, handle: &mut Self::Handle<'_>, width: i32, height: i32) -> i32;

    /// The fewest bytes from one row to the next, for the options set so far.
    fn minimum_stride(&self, handle: &mut Self::Handle<'_>) -> usize;

    /// Decodes into `pixels`, whose rows are `stride` bytes apart.
    fn decode(&self, handle: &mut Self::Handle<'_>, pixels: &mut [u8], stride: usize) -> i32;
}

fn picture_header<C: DecoderCalls>(
    calls: &C,
    encoded: &[u8],
    cancel: &CancelToken,
) -> Result<ImageHeader, ImageError> {
    with_decoder(calls, encoded, cancel, |_, source| Ok(source))
}

/// Decodes to at most `ask`'s sides, in premultiplied sRGB `RGBA_8888`. Premultiplied is the
/// platform's default.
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
        // Wiped on every return below, not only once `DecodedImage` has it.
        let mut pixels = Zeroizing::new(vec![0; rows.len()]);
        check_result(calls.decode(handle, &mut pixels, rows.stride()))?;
        check_cancel(cancel)?;
        DecodedImage::new(sides.width_px(), sides.height_px(), opaque, pixels)
    })
}

/// Runs `body` with an open decoder and its checked header. The decoder is deleted when this
/// returns or unwinds.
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

/// Sets a size and returns it: the platform's sampled size when it is close to the target, as that
/// costs no scaling, else the target. When the platform refuses the target as a scale, the sampled
/// size is tried once, however far off it is.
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

/// Both sides are within `MAX_IMAGE_SIDE_PX`, so they fit an `i32`.
fn set_target<C: DecoderCalls>(calls: &C, handle: &mut C::Handle<'_>, sides: Sides) -> i32 {
    calls.set_target_size(handle, sides.width_px() as i32, sides.height_px() as i32)
}

fn check_cancel(cancel: &CancelToken) -> Result<(), ImageError> {
    if cancel.is_cancelled() {
        return Err(ImageError::Cancelled);
    }
    Ok(())
}
