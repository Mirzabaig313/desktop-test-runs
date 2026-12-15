use super::*;

#[test]
fn compare_counts_differing_pixels_and_largest_delta() {
    // Three pixels in a row of width 3, then a second row.
    let a = [
        10, 20, 30, 255, /**/ 0, 0, 0, 0, /**/ 5, 5, 5, 5, //
        1, 1, 1, 1, /**/ 9, 9, 9, 9, /**/ 0, 0, 0, 0,
    ];
    let mut b = a;
    assert_eq!(compare_rgba(&a, &b, 3), ImageDifference::default());
    // Pixel (1, 0): one channel off by 3. Pixel (1, 1): two channels, off by 7 and 200.
    b[4 + 2] = 3;
    b[16 + 1] = 2;
    b[16 + 3] = 209;
    assert_eq!(
        compare_rgba(&a, &b, 3),
        ImageDifference {
            differing_pixels: 2,
            max_channel_delta: 200,
            first_differing_px: Some((1, 0)),
        }
    );
    // The difference has no direction.
    assert_eq!(compare_rgba(&b, &a, 3).max_channel_delta, 200);
}

#[test]
#[should_panic(expected = "differ in size")]
fn images_of_different_sizes_are_refused() {
    compare_rgba(&[0; 8], &[0; 4], 1);
}

/// An RGBA8 image of `pixels` pixels, every channel 100.
fn flat(pixels: usize) -> Vec<u8> {
    vec![100; pixels * 4]
}

/// `base` with `channel` (0 to 3) raised by `delta` on the first `count` pixels.
fn raised(base: &[u8], count: usize, channel: usize, delta: u8) -> Vec<u8> {
    let mut image = base.to_vec();
    for pixel in image.as_chunks_mut::<4>().0.iter_mut().take(count) {
        pixel[channel] += delta;
    }
    image
}

/// The difference of the flat image of `pixels` pixels and one that differs on `count` of them
/// by `delta` in `channel`, through `compare_rgba`.
fn measured(pixels: usize, count: usize, channel: usize, delta: u8) -> ImageDifference {
    let base = flat(pixels);
    compare_rgba(&base, &raised(&base, count, channel, delta), 4)
}

fn difference(differing_pixels: u64, max_channel_delta: u8) -> ImageDifference {
    ImageDifference {
        differing_pixels,
        max_channel_delta,
        first_differing_px: None,
    }
}

#[test]
fn the_bound_holds_at_015_percent() {
    // The Poco's surface: 0.15% of 3,494,608 pixels is 5,241.9, so 5,241 pass and 5,242 fail.
    let poco = 1268 * 2756;
    assert!(meets_coordinates_bound(&difference(5_241, 4), poco));
    assert!(!meets_coordinates_bound(&difference(5_242, 4), poco));
    // The Pixel 6's: 2,592,000 pixels, 3,888 pass and 3,889 fail.
    let pixel = 1080 * 2400;
    assert!(meets_coordinates_bound(&difference(3_888, 4), pixel));
    assert!(!meets_coordinates_bound(&difference(3_889, 4), pixel));
    // A size that is an exact multiple of ten thousand: exactly 0.15% passes ("at most").
    assert!(meets_coordinates_bound(&difference(15, 4), 10_000));
    assert!(!meets_coordinates_bound(&difference(16, 4), 10_000));
    // Nothing differing passes, even on an image with no pixels.
    assert!(meets_coordinates_bound(&difference(0, 0), 10_000));
    assert!(meets_coordinates_bound(&difference(0, 0), 0));
    // The same through the comparison, on a difference in green (not only red).
    assert!(meets_coordinates_bound(&measured(10_000, 15, 1, 4), 10_000));
    assert!(!meets_coordinates_bound(
        &measured(10_000, 16, 1, 4),
        10_000
    ));
}

#[test]
fn four_levels_pass_and_five_fail() {
    // The Poco's measured worst case: 4,604 pixels of 3,494,608, up to 4 levels.
    assert!(meets_coordinates_bound(&difference(4_604, 4), 1268 * 2756));
    // One pixel is far below 0.15% of 4,000, so the level decides.
    assert!(meets_coordinates_bound(&measured(4_000, 1, 3, 4), 4_000));
    assert!(!meets_coordinates_bound(&measured(4_000, 1, 3, 5), 4_000));
    assert!(!meets_coordinates_bound(&measured(4_000, 1, 2, 100), 4_000));
    // The level bound holds on a count at the pixel bound too.
    assert!(!meets_coordinates_bound(
        &measured(10_000, 15, 0, 5),
        10_000
    ));
}

#[test]
fn the_bounds_keep_their_values() {
    assert_eq!(MAX_DEVICE_CHANNEL_DELTA, 4);
    assert_eq!(MAX_DEVICE_DIFFERING_PIXELS_PER_TEN_THOUSAND, 15);
    assert_eq!(PIXELS_PER_TEN_THOUSAND_BASE, 10_000);
    // The reference renderer's own bound stays at one level on 0.1%.
    assert_eq!(MAX_REFERENCE_CHANNEL_DELTA, 1);
    assert_eq!(MAX_REFERENCE_DIFFERING_PIXELS_PER_MILLE, 1);
}

#[test]
fn buffers_of_different_lengths_are_refused() {
    assert_eq!(try_compare_rgba(&[0; 8], &[0; 4], 1), Err(SizesDiffer));
    assert_eq!(try_compare_rgba(&[], &[0; 4], 1), Err(SizesDiffer));
    assert_eq!(
        try_compare_rgba(&[0; 8], &[0; 8], 2),
        Ok(ImageDifference::default())
    );
}

#[test]
fn the_check_line_is_numbers_only() {
    // A position the line must not carry (design 10.4): the first differing pixel.
    let seen = ImageDifference {
        differing_pixels: 7,
        max_channel_delta: 1,
        first_differing_px: Some((4321, 8765)),
    };
    let line = identity_line(IdentityCheck::Coordinates, None, &seen, 3_494_608, true);
    assert_eq!(
        line,
        "identity stage=coordinates differing_pixels=7 max_channel_delta=1 pixels=3494608 pass=1"
    );
    assert!(!line.contains("4321") && !line.contains("8765"), "{line}");
    let line = identity_line(IdentityCheck::SelfCheck, None, &difference(0, 0), 10, false);
    assert_eq!(
        line,
        "identity stage=self differing_pixels=0 max_channel_delta=0 pixels=10 pass=0"
    );
    // Fixed keys; every value but the stage's name is digits.
    for token in line.split(' ').skip(2) {
        let (key, value) = token.split_once('=').expect("key=value");
        assert!(key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'));
        assert!(!value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()));
    }
}

#[test]
fn each_check_has_its_own_verdict() {
    let off_by_one = difference(1, 1);
    let poco = 1268 * 2756;
    // The coordinates check accepts a difference within the bound; the self check, which
    // compares a set with itself, accepts byte-identical images only.
    assert!(check_passes(IdentityCheck::Coordinates, &off_by_one, poco));
    assert!(!check_passes(IdentityCheck::SelfCheck, &off_by_one, poco));
    assert!(check_passes(
        IdentityCheck::SelfCheck,
        &difference(0, 0),
        poco
    ));
    assert!(!check_passes(
        IdentityCheck::Coordinates,
        &difference(1, 5),
        poco
    ));
}

#[test]
fn the_opaque_verdict_is_byte_equality() {
    let poco = 1268 * 2756;
    assert!(check_passes(IdentityCheck::Opaque, &difference(0, 0), poco));
    assert!(!check_passes(
        IdentityCheck::Opaque,
        &difference(1, 1),
        poco
    ));
}

#[test]
fn the_opaque_line_names_its_ordering() {
    let seen = ImageDifference {
        differing_pixels: 2,
        max_channel_delta: 5,
        first_differing_px: Some((4321, 8765)),
    };
    let depth = identity_line(
        IdentityCheck::Opaque,
        Some(FrameOrdering::Depth),
        &seen,
        10,
        false,
    );
    assert_eq!(
        depth,
        "identity stage=opaque order=depth differing_pixels=2 max_channel_delta=5 pixels=10 pass=0"
    );
    let runs = identity_line(
        IdentityCheck::Opaque,
        Some(FrameOrdering::Runs),
        &difference(0, 0),
        10,
        true,
    );
    assert_eq!(
        runs,
        "identity stage=opaque order=runs differing_pixels=0 max_channel_delta=0 pixels=10 pass=1"
    );
    // Counts and fixed words only: no position of the first differing pixel.
    assert!(
        !depth.contains("4321") && !depth.contains("8765"),
        "{depth}"
    );
}

#[test]
fn only_the_opaque_line_carries_an_ordering() {
    let line = identity_line(
        IdentityCheck::Clamp,
        Some(FrameOrdering::Depth),
        &difference(0, 0),
        10,
        true,
    );
    assert_eq!(
        line,
        "identity stage=clamp differing_pixels=0 max_channel_delta=0 pixels=10 pass=1"
    );
}

#[test]
fn the_clamp_check_accepts_identical_images_only() {
    let poco = 1268 * 2756;
    assert!(check_passes(IdentityCheck::Clamp, &difference(0, 0), poco));
    // One differing pixel of one level fails, though the coordinates bound would pass it.
    let off_by_one = difference(1, 1);
    assert!(check_passes(IdentityCheck::Coordinates, &off_by_one, poco));
    assert!(!check_passes(IdentityCheck::Clamp, &off_by_one, poco));
    let line = identity_line(IdentityCheck::Clamp, None, &off_by_one, 10, false);
    assert_eq!(
        line,
        "identity stage=clamp differing_pixels=1 max_channel_delta=1 pixels=10 pass=0"
    );
}

#[test]
fn the_partial_check_accepts_identical_images_only() {
    let poco = 1268 * 2756;
    assert!(check_passes(
        IdentityCheck::Partial,
        &difference(0, 0),
        poco
    ));
    // One differing pixel of one level is a stale or wrongly redrawn pixel: it fails, though the
    // coordinates bound would pass it.
    let off_by_one = difference(1, 1);
    assert!(check_passes(IdentityCheck::Coordinates, &off_by_one, poco));
    assert!(!check_passes(IdentityCheck::Partial, &off_by_one, poco));
}

#[test]
fn the_partial_line_has_its_own_keys() {
    // The first differing pixel is a position, and the max delta is not a key of this line.
    let seen = ImageDifference {
        differing_pixels: 7,
        max_channel_delta: 9,
        first_differing_px: Some((4321, 8765)),
    };
    let line = identity_line(IdentityCheck::Partial, None, &seen, 3_494_608, false);
    assert_eq!(
        line,
        "identity stage=partial differing=7 pixels=3494608 pass=0"
    );
    assert!(!line.contains("4321") && !line.contains("8765"), "{line}");
    let line = identity_line(IdentityCheck::Partial, None, &difference(0, 0), 10, true);
    assert_eq!(line, "identity stage=partial differing=0 pixels=10 pass=1");
}
