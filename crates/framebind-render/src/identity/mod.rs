//! Compares two images, and judges and logs the result for the lab's readback checks.
//!
//! A log line holds counts only. The position in [`ImageDifference`] says something about the
//! content, so it is never logged.

#[cfg(any(test, feature = "lab"))]
use crate::pack::opaque::FrameOrdering;
#[cfg(any(test, feature = "lab"))]
use crate::renderer_config::IdentityCheck;

const SIZES_DIFFER: &str = "compare_rgba: the two images differ in size";

/// For the reference renderer: 0.1 % of the pixels.
#[cfg(test)]
pub(crate) const MAX_REFERENCE_DIFFERING_PIXELS_PER_MILLE: u64 = 1;

/// For the reference renderer, in levels.
#[cfg(test)]
pub(crate) const MAX_REFERENCE_CHANNEL_DELTA: u8 = 1;

/// For the check on a device: 0.15 % of the pixels. Set from one phone with a Mali-G720.
#[cfg(any(test, feature = "lab"))]
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND: u64 = 15;

/// For the check on a device, in levels. Set from one phone with a Mali-G720.
#[cfg(any(test, feature = "lab"))]
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const MAX_DEVICE_CHANNEL_DELTA: u8 = 4;

#[cfg(any(test, feature = "lab"))]
const PIXELS_PER_TEN_THOUSAND_BASE: u64 = 10_000;

/// How two RGBA8 images differ. `Debug` prints `first_differing_px`, which is a position: log the
/// counts and not this value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageDifference {
    /// The number of pixels in which any channel differs.
    pub differing_pixels: u64,
    /// The largest difference in one channel.
    pub max_channel_delta: u8,
    /// The first pixel that differs, in row order, as `(x, y)`.
    pub first_differing_px: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SizesDiffer;

/// [`compare_rgba`] with an error in place of the panic.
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
            // `i % width` is below `width`, a `u32`.
            let y = u32::try_from(i / width).unwrap_or(u32::MAX);
            diff.first_differing_px = Some(((i % width) as u32, y));
        }
    }
    Ok(diff)
}

/// Compares two images of 4 bytes per pixel, in rows of `width` pixels.
///
/// # Panics
///
/// When the images differ in size.
pub fn compare_rgba(a: &[u8], b: &[u8], width: u32) -> ImageDifference {
    match try_compare_rgba(a, b, width) {
        Ok(diff) => diff,
        Err(SizesDiffer) => panic!("{SIZES_DIFFER}"),
    }
}

/// Whether `difference` is within the limits for a device. The pixel limit is rounded down.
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

/// Whether `difference` passes `check`. All but the coordinates check want equal images.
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

/// The value of `order=` in a log line.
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

/// The log line of a check. `ordering` is printed for the opaque check only. A partial check passes
/// only on equal images, so its line has no `max_channel_delta`.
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
