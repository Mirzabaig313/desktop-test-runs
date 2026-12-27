//! The entries of the fuzz targets `image_profile` and `image_decode` in `fuzz/`: the bytes go to
//! the private readers and decoders. The module exists only when cargo-fuzz builds, with
//! `--cfg fuzzing`, so the public-API list and the stable build never see it.

use framebind_core::image::{DecodeAsk, ImageError, ImageHeader};
use framebind_core::plugin::CancelToken;
use framebind_host::picture_format::{Format, check_whole};
use framebind_host::picture_size::Target;

use crate::budget::{Budget, FIXED_WORK_BYTES, LargeWork, Limits, probe};
use crate::color::{ColorConversion, StoredColor};
use crate::decoder::decode_as;
use crate::orientation::Orientation;

/// The working memory the target allows a decode: enough for every path, and little enough for some
/// hundred decodes a second.
const FUZZ_WORK_BYTES: u64 = 64 << 20;

/// The most pixels the target draws. A GIF of 100 bytes can name a screen of 108 million, which
/// takes the instrumented build longer than a run allows an input. Larger pictures are the crate's
/// tests' part.
const FUZZ_PIXELS: u64 = 24_000_000;

/// Decodes the bytes after the first as a picture. The first names the format and the ask, so a
/// file whose container was broken still reaches the decoder of its format. Answers the bytes the
/// decode may have held at once: what it reserved, and at least the part that every estimate has. A
/// decode that was refused for its size may have held that part only.
///
/// A picture that decodes has the sides its header and the ask lead to, no colour above its alpha,
/// and is marked opaque only when it is.
pub fn image_decode(input: &[u8]) -> u64 {
    let Some((&mode, encoded)) = input.split_first() else {
        return FIXED_WORK_BYTES;
    };
    let format = [Format::Png, Format::Jpeg, Format::WebP, Format::Gif][usize::from(mode & 3)];
    let (width, height) = [(64, 64), (4_096, 4_096), (3, 5), (300, 40)][usize::from(mode >> 2 & 3)];
    let ask = DecodeAsk::new(width, height);
    let _ = check_whole(encoded);
    probe::take_reserved();
    let limits = Limits {
        work_bytes: FUZZ_WORK_BYTES,
        ..Limits::SHIPPED
    };
    let large = LargeWork::new();
    let budget = Budget::new(limits, &CancelToken::new(), &large);
    let answer = decode_as(format, encoded, ask, FUZZ_PIXELS, &budget);
    if let Ok((header, image)) = &answer {
        check_sides(*header, ask, (image.width_px(), image.height_px()));
        let (pixels, rest) = image.pixels().as_chunks::<4>();
        assert!(rest.is_empty());
        let mut opaque = true;
        for [red, green, blue, alpha] in pixels {
            assert!(red.max(green).max(blue) <= alpha);
            opaque &= *alpha == u8::MAX;
        }
        assert_eq!(image.is_opaque(), opaque);
    }
    if answer.is_err_and(|error| error == ImageError::TooManyPixels) {
        return FIXED_WORK_BYTES;
    }
    probe::take_reserved().max(FIXED_WORK_BYTES)
}

fn check_sides(header: ImageHeader, ask: DecodeAsk, sides: (u32, u32)) {
    let target = Target::new(header, ask).sides;
    assert_eq!(sides, (target.width_px(), target.height_px()));
    assert!(sides.0 <= header.width_px() && sides.1 <= header.height_px());
}

/// Reads `bytes` as a colour profile, for a grey and for a coloured picture, and as an EXIF block.
/// A conversion changes no alpha and no byte past the last whole pixel, and an orientation keeps
/// each pixel of a small picture in a place of its own inside the turned sides.
pub fn image_profile(bytes: &[u8]) {
    for stored in [StoredColor::Grey, StoredColor::Rgb] {
        if let Some(conversion) = ColorConversion::from_profile(bytes, stored) {
            check_conversion(&conversion);
        }
    }
    check_orientation(Orientation::from_exif(bytes));
}

fn check_conversion(conversion: &ColorConversion) {
    let mut row: Vec<u8> = (0..=u8::MAX)
        .flat_map(|level| [level, level.rotate_left(3), !level, level])
        .collect();
    row.extend([1, 2, 3]);
    conversion.convert_row(&mut row);
    let (pixels, rest) = row.as_chunks::<4>();
    assert!((0..=u8::MAX).eq(pixels.iter().map(|pixel| pixel[3])));
    assert_eq!(rest, [1, 2, 3]);
}

fn check_orientation(orientation: Orientation) {
    let stored = (3, 2);
    let (width, height) = orientation.turned_sides(stored);
    let mut seen = [false; 6];
    for y in 0..stored.1 {
        for x in 0..stored.0 {
            let (x, y) = orientation.upright_position((x, y), stored);
            assert!(x < width && y < height);
            let place = &mut seen[(y * width + x) as usize];
            assert!(!std::mem::replace(place, true));
        }
    }
}
