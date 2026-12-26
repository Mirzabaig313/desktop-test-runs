//! Comparing two images byte for byte: how many pixels differ, by how much at most, and where
//! the first one is; and the verdicts that read such a difference against the bounds of the
//! lab's readback check (`vulkan/lab/readback/mod.rs`). The reference renderer's tests compare whole
//! images with `compare_rgba`, and `testing::reference` re-exports it.
//!
//! Nothing here holds a pixel past a call. The line the readback check logs carries counts
//! only: never a pixel, a hash or a position (rule 7), so [`identity_line`] does
//! not print `first_differing_px`, and nothing here formats an [`ImageDifference`] with `Debug`.

#[cfg(any(test, feature = "lab"))]
use crate::pack::opaque::FrameOrdering;
#[cfg(any(test, feature = "lab"))]
use crate::renderer_config::IdentityCheck;

/// The panic message when two images to compare are not the same size.
const SIZES_DIFFER: &str = "compare_rgba: the two images differ in size";

/// The most pixels of a thousand that may differ between the two routings of a scene under the
/// bound the reference renderer's own tests hold stage 0b to: 1, which is 0.1% of the pixels of
/// the compared image. The device check has its own, wider bound
/// ([`MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND`]).
#[cfg(test)]
pub(crate) const MAX_REFERENCE_DIFFERING_PIXELS_PER_MILLE: u64 = 1;

/// The most levels one channel of one pixel may differ by under the bound the reference
/// renderer's own tests hold stage 0b to. The device check has its own, wider bound
/// ([`MAX_DEVICE_CHANNEL_DELTA`]).
#[cfg(test)]
pub(crate) const MAX_REFERENCE_CHANNEL_DELTA: u8 = 1;

/// The most pixels of ten thousand that may differ between the two routings of a scene under
/// the device check's bound: 15, which is 0.15% of the pixels of the compared image. The bound
/// is per scene, and its denominator is the surface's pixel count. It was set from one device,
/// the Poco X8 Pro (Mali-G720), on 2026-11-27 (decision D-RENDER-15).
#[cfg(any(test, feature = "lab"))]
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND: u64 = 15;

/// The most levels one channel of one pixel may differ by under the device check's bound: 4. It
/// was set from one device, the Poco X8 Pro (Mali-G720), on 2026-11-27 (decision D-RENDER-15).
#[cfg(any(test, feature = "lab"))]
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const MAX_DEVICE_CHANNEL_DELTA: u8 = 4;

/// Ten thousand: the denominator of [`MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND`].
#[cfg(any(test, feature = "lab"))]
const PIXELS_PER_TEN_THOUSAND_BASE: u64 = 10_000;

/// How two RGBA8 images differ: numbers only, no pixel. It is read, not built: a new field may
/// be added.
///
/// `Debug` prints `first_differing_px`, which is a position: log the counts, not this value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageDifference {
    /// Pixels where any channel differs.
    pub differing_pixels: u64,
    /// The largest difference of one channel, over every pixel.
    pub max_channel_delta: u8,
    /// The first differing pixel in row order, as `(x, y)` in pixels.
    pub first_differing_px: Option<(u32, u32)>,
}

/// Two images to compare are not the same size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SizesDiffer;

/// Compares two images of 4 bytes a pixel (R, G, B, A), rows of `width` pixels; an error when
/// the two slices differ in length.
pub(crate) fn try_compare_rgba(
    a: &[u8],
    b: &[u8],
    width: u32,
) -> Result<ImageDifference, SizesDiffer> {
    if a.len() != b.len() {
        return Err(SizesDiffer);
    }
    let mut diff = ImageDifference::default();
    let (pixels_a, pixels_b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
    for (i, (pa, pb)) in pixels_a.iter().zip(pixels_b).enumerate() {
        let delta = pa.iter().zip(pb).map(|(x, y)| x.abs_diff(*y)).max();
        let Some(delta @ 1..) = delta else {
            continue;
        };
        diff.differing_pixels += 1;
        diff.max_channel_delta = diff.max_channel_delta.max(delta);
        if diff.first_differing_px.is_none() {
            let i = i as u64;
            let width = u64::from(width.max(1));
            // `i % width` is below `width`, a u32; a row past u32::MAX reads as u32::MAX.
            let y = u32::try_from(i / width).unwrap_or(u32::MAX);
            diff.first_differing_px = Some(((i % width) as u32, y));
        }
    }
    Ok(diff)
}

/// Compares two images of 4 bytes a pixel (R, G, B, A), rows of `width` pixels.
///
/// # Panics
///
/// When the two slices differ in length: the caller compares images of one size.
pub fn compare_rgba(a: &[u8], b: &[u8], width: u32) -> ImageDifference {
    match try_compare_rgba(a, b, width) {
        Ok(diff) => diff,
        Err(SizesDiffer) => panic!("{SIZES_DIFFER}"),
    }
}

/// Whether `difference`, over an image of `pixels` pixels, is within the device check's bound
/// for stage 0b: at most [`MAX_DEVICE_CHANNEL_DELTA`] levels in any channel and at most
/// [`MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND`] pixels of ten thousand (0.15%) differing.
/// The count is compared with the bound rounded down to a whole pixel (5,241 of 3,494,608), so
/// "at most" holds exactly: a count equal to the bound passes and one more fails.
#[cfg(any(test, feature = "lab"))]
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn meets_coordinates_bound(difference: &ImageDifference, pixels: u64) -> bool {
    let most_pixels = pixels.saturating_mul(MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND)
        / PIXELS_PER_TEN_THOUSAND_BASE;
    difference.differing_pixels <= most_pixels
        && difference.max_channel_delta <= MAX_DEVICE_CHANNEL_DELTA
}

/// Whether `difference` passes `check`: the coordinates check by stage 0b's bound, the self
/// check, the clamp check, the partial check and the opaque check byte for byte.
#[cfg(any(test, feature = "lab"))]
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn check_passes(
    check: IdentityCheck,
    difference: &ImageDifference,
    pixels: u64,
) -> bool {
    match check {
        IdentityCheck::Coordinates => meets_coordinates_bound(difference, pixels),
        IdentityCheck::SelfCheck
        | IdentityCheck::Clamp
        | IdentityCheck::Partial
        | IdentityCheck::Opaque => difference.differing_pixels == 0,
    }
}

/// The word an ordering has in the opaque check's line.
#[cfg(any(test, feature = "lab"))]
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
fn ordering_name(ordering: FrameOrdering) -> &'static str {
    match ordering {
        FrameOrdering::Depth => "depth",
        FrameOrdering::Runs => "runs",
    }
}

/// The log line of one readback check: fixed keys and numbers only, and the check's name.
/// `first_differing_px` is left out on purpose: it is a position in the image. The partial
/// check's line has no `max_channel_delta`: it passes only on equal images, so the count says
/// all. The opaque check compares stage 1's image with stage 2's in each ordering, one line for
/// each comparison, so its line names the `ordering` compared (`order=depth` or `order=runs`);
/// no other check's line carries one, and an opaque line asked for without an ordering says
/// `order=none`.
#[cfg(any(test, feature = "lab"))]
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn identity_line(
    check: IdentityCheck,
    ordering: Option<FrameOrdering>,
    difference: &ImageDifference,
    pixels: u64,
    pass: bool,
) -> String {
    let mut order = String::new();
    let stage = match check {
        IdentityCheck::Coordinates => "coordinates",
        IdentityCheck::SelfCheck => "self",
        IdentityCheck::Clamp => "clamp",
        IdentityCheck::Opaque => {
            order = format!(" order={}", ordering.map_or("none", ordering_name));
            "opaque"
        }
        IdentityCheck::Partial => {
            return format!(
                "identity stage=partial differing={} pixels={pixels} pass={}",
                difference.differing_pixels,
                u8::from(pass),
            );
        }
    };
    format!(
        "identity stage={stage}{order} differing_pixels={} max_channel_delta={} pixels={pixels} pass={}",
        difference.differing_pixels,
        difference.max_channel_delta,
        u8::from(pass),
    )
}

#[cfg(test)]
mod tests;
