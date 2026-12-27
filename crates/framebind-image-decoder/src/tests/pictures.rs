//! Whole files and the pixels they decode to. The expected pixels are the ones the file was made
//! from, or are worked out in the test, never read from the decoder.

use framebind_core::image::DecodeAsk;

use super::files::{
    ADOBE_PLAIN, GifFrame, Jpeg, Scans, WebPKind, anmf, exif, gif, ihdr, interlaced_rows, jpeg,
    lossless_head, noise, png, png_chunk, png_of, put_single_code, riff, stored_zlib, unfiltered,
    vp8x, webp, webp_chunk, zeros_zlib,
};
use super::{decode, header, sides, whole};

/// The Apple decoder's test pictures: a grey 8 by 8 picture in several formats, and a JPEG whose
/// left half is red and right half blue, with the EXIF orientation 6.
macro_rules! apple_picture {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../framebind-apple/src/image_decoder/fixtures/",
            $name
        ))
    };
}

/// RGBA as the decoder answers it: premultiplied, each product rounded to the nearest level.
fn premultiplied(rgba: &[u8]) -> Vec<u8> {
    let (pixels, _) = rgba.as_chunks::<4>();
    let times = |level: u8, alpha: u8| (f64::from(level) * f64::from(alpha) / 255.0).round() as u8;
    pixels
        .iter()
        .flat_map(|&[red, green, blue, alpha]| {
            [
                times(red, alpha),
                times(green, alpha),
                times(blue, alpha),
                alpha,
            ]
        })
        .collect()
}

fn with_alpha(rgb: &[u8]) -> Vec<u8> {
    let (pixels, _) = rgb.as_chunks::<3>();
    pixels
        .iter()
        .flat_map(|&[red, green, blue]| [red, green, blue, 255])
        .collect()
}

/// The largest difference between two pictures' levels.
fn furthest(one: &[u8], other: &[u8]) -> u8 {
    assert_eq!(one.len(), other.len());
    one.iter()
        .zip(other)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0)
}

#[test]
fn a_png_decodes_premultiplied_srgb() {
    // Opaque red, half-transparent green, clear blue, opaque white.
    let pixels = [
        255, 0, 0, 255, 0, 255, 0, 128, //
        0, 0, 255, 0, 255, 255, 255, 255,
    ];
    let image = decode(&png((2, 2), 4, &pixels), whole()).expect("decodes");
    assert_eq!(sides(&image), (2, 2));
    assert!(!image.is_opaque());
    assert_eq!(
        image.pixels(),
        [
            255, 0, 0, 255, 0, 128, 0, 128, //
            0, 0, 0, 0, 255, 255, 255, 255,
        ]
    );
}

#[test]
fn every_png_sample_count_decodes() {
    let size = (13, 7);
    for samples in 1..=4 {
        let data = noise(13 * 7 * usize::from(samples));
        let rgba: Vec<u8> = data
            .chunks(samples.into())
            .flat_map(|pixel| match *pixel {
                [grey] => [grey, grey, grey, 255],
                [grey, alpha] => [grey, grey, grey, alpha],
                [red, green, blue] => [red, green, blue, 255],
                [red, green, blue, alpha] => [red, green, blue, alpha],
                _ => unreachable!("1 to 4 samples"),
            })
            .collect();
        let image = decode(&png(size, samples, &data), whole()).expect("decodes");
        assert_eq!(image.pixels(), premultiplied(&rgba), "{samples} samples");
        assert_eq!(image.is_opaque(), samples % 2 == 1, "{samples} samples");
    }
}

#[test]
fn an_interlaced_png_equals_the_plain_one() {
    // Sides under 8 leave some of the seven passes empty.
    for size in [(1, 1), (3, 2), (4, 9), (8, 8), (21, 13)] {
        let data = noise(size.0 as usize * size.1 as usize * 4);
        let interlaced = png_of(&[
            (b"IHDR", &ihdr(size, 8, 6, true)),
            (b"IDAT", &stored_zlib(&interlaced_rows(size, 4, &data))),
        ]);
        let image = decode(&interlaced, whole()).expect("decodes");
        assert_eq!(image.pixels(), premultiplied(&data), "{size:?}");
        let ask = DecodeAsk::new(5, 5);
        let plain = decode(&png(size, 4, &data), ask).expect("decodes");
        let image = decode(&interlaced, ask).expect("decodes");
        assert_eq!(image.pixels(), plain.pixels(), "{size:?} scaled");
    }
}

#[test]
fn a_16_bit_png_decodes() {
    // Two pixels of red, green and blue; the high byte of each sample is its level.
    let samples = [
        0x12, 0x34, 0xff, 0xff, 0x00, 0x00, //
        0x80, 0x00, 0x01, 0xff, 0x7f, 0x10,
    ];
    let file = png_of(&[
        (b"IHDR", &ihdr((2, 1), 16, 2, false)),
        (b"IDAT", &stored_zlib(&unfiltered(&samples, 12))),
    ]);
    let image = decode(&file, whole()).expect("decodes");
    let expected = [0x12, 0xff, 0x00, 255, 0x80, 0x01, 0x7f, 255];
    assert!(furthest(image.pixels(), &expected) <= 1);
    assert!(image.is_opaque());
}

#[test]
fn a_palette_png_keeps_its_transparency() {
    // Four colours in 2 bits a pixel; the second is half transparent and the third clear.
    let palette = [10, 20, 30, 200, 100, 50, 1, 2, 3, 255, 255, 255];
    let file = png_of(&[
        (b"IHDR", &ihdr((5, 1), 2, 3, false)),
        (b"PLTE", &palette),
        (b"tRNS", &[255, 128, 0]),
        // The numbers 0, 1, 2, 3 and 0.
        (b"IDAT", &stored_zlib(&[0, 0b0001_1011, 0b0000_0000])),
    ]);
    let image = decode(&file, whole()).expect("decodes");
    let expected = premultiplied(&[
        10, 20, 30, 255, 200, 100, 50, 128, 1, 2, 3, 0, 255, 255, 255, 255, 10, 20, 30, 255,
    ]);
    assert_eq!(image.pixels(), expected);
    assert!(!image.is_opaque());
}

#[test]
fn a_transparent_colour_png_decodes() {
    // The grey level 7 is transparent, and the colour (1, 2, 3).
    let grey = png_of(&[
        (b"IHDR", &ihdr((2, 1), 8, 0, false)),
        (b"tRNS", &[0, 7]),
        (b"IDAT", &stored_zlib(&[0, 7, 8])),
    ]);
    let image = decode(&grey, whole()).expect("decodes");
    assert_eq!(image.pixels(), [0, 0, 0, 0, 8, 8, 8, 255]);
    let color = png_of(&[
        (b"IHDR", &ihdr((2, 1), 8, 2, false)),
        (b"tRNS", &[0, 1, 0, 2, 0, 3]),
        (b"IDAT", &stored_zlib(&[0, 1, 2, 3, 3, 2, 1])),
    ]);
    let image = decode(&color, whole()).expect("decodes");
    assert_eq!(image.pixels(), [0, 0, 0, 0, 3, 2, 1, 255]);
}

#[test]
fn an_opaque_jpeg_is_marked_opaque() {
    let image = decode(apple_picture!("opaque.jpg"), whole()).expect("decodes");
    assert_eq!(sides(&image), (8, 8));
    assert!(image.is_opaque());
    assert!(image.pixels().chunks(4).all(|pixel| pixel[3] == 255));
}

#[test]
fn every_offered_format_decodes() {
    // The same grey picture, so each format answers the grey that the JPEG does, or nearly.
    let grey = decode(apple_picture!("opaque.jpg"), whole()).expect("decodes");
    let pictures: [(&str, &[u8]); 2] = [
        ("gif", apple_picture!("opaque.gif")),
        ("webp", apple_picture!("opaque.webp")),
    ];
    for (name, encoded) in pictures {
        let image = decode(encoded, whole()).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert_eq!(sides(&image), (8, 8), "{name}");
        assert!(image.is_opaque(), "{name}");
        assert!(furthest(image.pixels(), grey.pixels()) <= 2, "{name}");
    }
}

#[test]
fn a_jpeg_decodes_in_every_scan_order() {
    let color = |x: usize, y: usize| [x as u8 * 60, y as u8 * 40, 255 - (x * y) as u8 * 20];
    // The sides end inside a block.
    let size = (29, 34);
    for scans in [Scans::Together, Scans::Apart, Scans::Progressive] {
        let image = decode(&jpeg(size, scans, color), whole()).expect("decodes");
        assert_eq!(sides(&image), (29, 34));
        for (index, pixel) in image.pixels().chunks(4).enumerate() {
            let [red, green, blue] = color(index % 29 / 8, index / 29 / 8);
            assert_eq!(pixel, [red, green, blue, 255], "{scans:?}, pixel {index}");
        }
    }
}

#[test]
fn a_grey_and_a_subsampled_jpeg_decode() {
    // Brightness alone, and brightness with colour at half its size that says "grey": both are the
    // brightness as it is.
    let level = |x: usize, y: usize| (x * 40 + y * 25) as u8;
    let grey: &[(u8, u8)] = &[(1, 1)];
    let halved: &[(u8, u8)] = &[(2, 2), (1, 1), (1, 1)];
    let halved_across: &[(u8, u8)] = &[(2, 1), (1, 1), (1, 1)];
    for components in [grey, halved, halved_across] {
        for scans in [Scans::Together, Scans::Apart, Scans::Progressive] {
            let file = Jpeg {
                sides: (39, 25),
                components,
                scans,
                segments: &[],
            }
            .file(|component, x, y| if component == 0 { level(x, y) } else { 128 });
            let image = decode(&file, whole()).expect("decodes");
            for (index, pixel) in image.pixels().chunks(4).enumerate() {
                let level = level(index % 39 / 8, index / 39 / 8);
                assert_eq!(
                    pixel,
                    [level, level, level, 255],
                    "{components:?}, {scans:?}, pixel {index}"
                );
            }
        }
    }
}

#[test]
fn a_cmyk_jpeg_decodes() {
    // Adobe stores ink inverted, so 255 is no ink: each colour is its level times black's.
    let ink = [200, 100, 255, 128];
    let file = Jpeg {
        sides: (16, 8),
        components: &[(1, 1); 4],
        scans: Scans::Together,
        segments: &[ADOBE_PLAIN],
    }
    .file(|component, _, _| ink[component]);
    let image = decode(&file, whole()).expect("decodes");
    // 200 × 128 / 255 = 100.4, 100 × 128 / 255 = 50.2, 255 × 128 / 255 = 128.
    for pixel in image.pixels().chunks(4) {
        assert!(furthest(pixel, &[100, 50, 128, 255]) <= 1, "{pixel:?}");
    }
}

#[test]
fn a_lossless_webp_equals_its_picture() {
    let size = (31, 17);
    let rgba = noise(31 * 17 * 4);
    let file = webp(size, WebPKind::Lossless, &rgba);
    let image = decode(&file, whole()).expect("decodes");
    assert_eq!(image.pixels(), premultiplied(&rgba));
    assert!(!image.is_opaque());
    let rgb = noise(31 * 17 * 3);
    let file = webp(size, WebPKind::Lossless, &rgb);
    let image = decode(&file, whole()).expect("decodes");
    assert_eq!(image.pixels(), with_alpha(&rgb));
    assert!(image.is_opaque());
}

#[test]
fn a_webp_that_names_no_alpha_is_opaque() {
    // One colour whose alpha is 7, in a file whose head says that alpha is not used, and then is.
    for has_alpha in [false, true] {
        let mut bits = lossless_head((3, 3), has_alpha);
        // No transform, no colour cache, one group of codes.
        bits.put(0, 3);
        for symbol in [20, 10, 30, 7, 0] {
            put_single_code(&mut bits, symbol);
        }
        let image = decode(&riff(&[(b"VP8L", &bits.bytes)]), whole()).expect("decodes");
        assert_eq!(image.is_opaque(), !has_alpha);
        let expected = if has_alpha {
            [0, 1, 1, 7]
        } else {
            [10, 20, 30, 255]
        };
        assert_eq!(image.pixels()[..4], expected);
    }
}

/// A smooth picture, which a lossy format keeps closely.
fn ramp(width: usize, height: usize, alpha: bool) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let grey = (60 + x + y) as u8;
            let pixel = [grey, grey, grey, (255 - 2 * x) as u8];
            pixel.into_iter().take(if alpha { 4 } else { 3 })
        })
        .collect()
}

#[test]
fn a_lossy_webp_is_near_its_picture() {
    let rgb = ramp(48, 32, false);
    let image = decode(&webp((48, 32), WebPKind::Lossy, &rgb), whole()).expect("decodes");
    assert_eq!(sides(&image), (48, 32));
    assert!(image.is_opaque());
    assert!(furthest(image.pixels(), &with_alpha(&rgb)) <= 8);
    let rgba = ramp(48, 32, true);
    let image = decode(&webp((48, 32), WebPKind::Lossy, &rgba), whole()).expect("decodes");
    assert!(!image.is_opaque());
    // The alpha is stored without loss.
    let alphas = |pixels: &[u8]| -> Vec<u8> { pixels.chunks(4).map(|pixel| pixel[3]).collect() };
    assert_eq!(alphas(image.pixels()), alphas(&rgba));
    assert!(furthest(image.pixels(), &premultiplied(&rgba)) <= 8);
}

#[test]
fn an_animated_webp_shows_its_first_frame() {
    let first = noise(6 * 4 * 4);
    let second = noise(6 * 4 * 4 + 1)[1..].to_vec();
    let data = |pixels: &[u8]| webp_chunk(&webp((6, 4), WebPKind::Lossless, pixels), b"VP8L");
    let (first_data, second_data) = (data(&first), data(&second));
    let file = riff(&[
        (b"VP8X", &vp8x(0x12, (10, 9))),
        (b"ANIM", &[0; 6]),
        (b"ANMF", &anmf((2, 4), (6, 4), &[(b"VP8L", &first_data)])),
        (b"ANMF", &anmf((0, 0), (6, 4), &[(b"VP8L", &second_data)])),
    ]);
    assert_eq!(header(&file), Ok((10, 9)));
    let image = decode(&file, whole()).expect("decodes");
    let first = premultiplied(&first);
    for (index, pixel) in image.pixels().chunks(4).enumerate() {
        let (x, y) = (index % 10, index / 10);
        let expected = if (2..8).contains(&x) && (4..8).contains(&y) {
            let at = ((y - 4) * 6 + x - 2) * 4;
            &first[at..at + 4]
        } else {
            &[0; 4]
        };
        assert_eq!(pixel, expected, "({x}, {y})");
    }
}

#[test]
fn an_animated_lossy_webp_keeps_its_alpha() {
    let rgba = ramp(20, 18, true);
    let still = webp((20, 18), WebPKind::Lossy, &rgba);
    let (alpha, data) = (webp_chunk(&still, b"ALPH"), webp_chunk(&still, b"VP8 "));
    let frame = anmf((0, 0), (20, 18), &[(b"ALPH", &alpha), (b"VP8 ", &data)]);
    let file = riff(&[(b"VP8X", &vp8x(0x02, (20, 18))), (b"ANMF", &frame)]);
    let image = decode(&file, whole()).expect("decodes");
    let still = decode(&still, whole()).expect("decodes");
    assert_eq!(image.pixels(), still.pixels());
}

const PALETTE: [u8; 12] = [10, 20, 30, 200, 100, 50, 1, 2, 3, 255, 255, 255];

#[test]
fn the_first_gif_frame_sits_on_its_screen() {
    let frame = GifFrame {
        place: (1, 2),
        sides: (3, 2),
        numbers: &[0, 1, 2, 3, 2, 1],
        transparent: Some(2),
        interlaced: false,
    };
    let second = GifFrame {
        numbers: &[3; 6],
        transparent: None,
        ..frame
    };
    let image = decode(&gif((5, 5), &PALETTE, &[frame, second]), whole()).expect("decodes");
    assert_eq!(sides(&image), (5, 5));
    assert!(!image.is_opaque());
    let mut expected = [[0u8; 4]; 25];
    expected[2 * 5 + 1] = [10, 20, 30, 255];
    expected[2 * 5 + 2] = [200, 100, 50, 255];
    expected[3 * 5 + 1] = [255, 255, 255, 255];
    expected[3 * 5 + 3] = [200, 100, 50, 255];
    assert_eq!(image.pixels(), expected.as_flattened());
}

#[test]
fn an_interlaced_gif_equals_the_plain_one() {
    for height in [1u16, 2, 5, 8, 19] {
        let numbers: Vec<u8> = noise(7 * usize::from(height))
            .iter()
            .map(|level| level % 4)
            .collect();
        let plain = GifFrame {
            place: (0, 0),
            sides: (7, height),
            numbers: &numbers,
            transparent: None,
            interlaced: false,
        };
        let interlaced = GifFrame {
            interlaced: true,
            ..plain
        };
        let expected: Vec<u8> = numbers
            .iter()
            .flat_map(|&number| {
                let at = usize::from(number) * 3;
                [PALETTE[at], PALETTE[at + 1], PALETTE[at + 2], 255]
            })
            .collect();
        for frame in [plain, interlaced] {
            let image = decode(&gif((7, height), &PALETTE, &[frame]), whole()).expect("decodes");
            assert_eq!(image.pixels(), expected, "{height} rows");
            assert!(image.is_opaque());
        }
    }
}

#[test]
fn a_gif_frame_past_its_screen_is_cut() {
    let frame = GifFrame {
        place: (1, 1),
        sides: (3, 3),
        numbers: &[0, 1, 1, 1, 0, 0, 0, 0, 0],
        transparent: None,
        interlaced: false,
    };
    for interlaced in [false, true] {
        let frame = GifFrame {
            interlaced,
            ..frame
        };
        let image = decode(&gif((3, 3), &PALETTE, &[frame]), whole()).expect("decodes");
        let mut expected = [[0u8; 4]; 9];
        expected[4] = [10, 20, 30, 255];
        expected[5] = [200, 100, 50, 255];
        expected[7] = [200, 100, 50, 255];
        expected[8] = [10, 20, 30, 255];
        assert_eq!(image.pixels(), expected.as_flattened());
    }
}

#[test]
fn a_rotated_jpeg_decodes_upright() {
    let rotated = apple_picture!("rotated.jpg");
    assert_eq!(header(rotated), Ok((8, 16)));
    let image = decode(rotated, whole()).expect("decodes");
    assert_eq!(sides(&image), (8, 16));
    // A quarter turn clockwise puts the stored left half, which is red, on top.
    let at = |x: usize, y: usize| &image.pixels()[(y * 8 + x) * 4..][..3];
    assert!(furthest(at(4, 3), &[255, 0, 0]) < 60, "{:?}", at(4, 3));
    assert!(furthest(at(4, 12), &[0, 0, 255]) < 60, "{:?}", at(4, 12));
}

#[test]
fn a_png_and_a_webp_turn_upright() {
    // Stored: three pixels in one row. Orientation 6 puts the first on top.
    let rgb = [1, 2, 3, 4, 5, 6, 7, 8, 9];
    let rows = stored_zlib(&unfiltered(&rgb, 9));
    let png = png_of(&[
        (b"IHDR", &ihdr((3, 1), 8, 2, false)),
        (b"eXIf", &exif(6)),
        (b"IDAT", &rows),
    ]);
    let data = webp_chunk(&webp((3, 1), WebPKind::Lossless, &rgb), b"VP8L");
    let webp = riff(&[
        (b"VP8X", &vp8x(0x08, (3, 1))),
        (b"VP8L", &data),
        (b"EXIF", &exif(6)),
    ]);
    for file in [png, webp] {
        assert_eq!(header(&file), Ok((1, 3)));
        let image = decode(&file, whole()).expect("decodes");
        assert_eq!(sides(&image), (1, 3));
        assert_eq!(image.pixels(), with_alpha(&rgb));
    }
}

#[test]
fn what_follows_a_png_is_not_read() {
    let mut file = png((3, 1), 3, &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    file.extend(png_chunk(b"eXIf", &exif(6)));
    assert_eq!(header(&file), Ok((3, 1)));
}

#[test]
fn a_profile_of_any_length_refuses_no_png() {
    // The package takes a row's memory from the same limit as the unpacked profile before it, so a
    // profile just below the limit left too little for the row.
    let sides = (8_000, 2);
    let pixels = noise(8_000 * 2 * 4);
    let expected = decode(&png(sides, 4, &pixels), whole()).expect("decodes");
    let rows = stored_zlib(&unfiltered(&pixels, 8_000 * 4));
    for length in [1_000, 225_000, 250_000, 262_000, 300_000] {
        let profile = [&b"P\0\0"[..], &zeros_zlib(length)].concat();
        let file = png_of(&[
            (b"IHDR", &ihdr(sides, 8, 6, false)),
            (b"iCCP", &profile),
            (b"IDAT", &rows),
        ]);
        let image = decode(&file, whole());
        assert_eq!(
            image.expect("decodes").pixels(),
            expected.pixels(),
            "{length}"
        );
    }
}

#[test]
fn an_ask_scales_down_keeping_the_aspect() {
    let rotated = apple_picture!("rotated.jpg");
    let image = decode(rotated, DecodeAsk::new(100, 8)).expect("decodes");
    assert_eq!(sides(&image), (4, 8));
    let file = png((40, 30), 1, &[9; 1200]);
    let image = decode(&file, DecodeAsk::new(10, 4_096)).expect("decodes");
    assert_eq!(sides(&image), (10, 8));
    let image = decode(&file, DecodeAsk::new(1, 1)).expect("decodes");
    assert_eq!(sides(&image), (1, 1));
}

#[test]
fn the_target_never_scales_up() {
    let image = decode(&png((5, 4), 1, &[9; 20]), whole()).expect("decodes");
    assert_eq!(sides(&image), (5, 4));
}

#[test]
fn a_target_past_the_byte_cap_shrinks() {
    let color = |x: usize, y: usize| [x as u8, y as u8, 7];
    let file = jpeg((3000, 2000), Scans::Together, color);
    let image = decode(&file, whole()).expect("the shrunk target fits");
    // The largest picture of 3 by 2 that holds at most 4,194,304 pixels.
    assert_eq!(sides(&image), (2508, 1672));
}

/// The mean of the area each target pixel covers, worked out in floating point from the picture's
/// premultiplied pixels: the slow and plain way.
fn scaled(from: &[u8], (width, height): (usize, usize), to: (usize, usize)) -> Vec<u8> {
    let share = |source: usize, target: usize, from: usize, to: usize| {
        let step = from as f64 / to as f64;
        let (start, end) = (target as f64 * step, (target + 1) as f64 * step);
        (end.min(source as f64 + 1.0) - start.max(source as f64)).max(0.0)
    };
    let mut out = Vec::new();
    for ty in 0..to.1 {
        for tx in 0..to.0 {
            let (mut sums, mut area) = ([0.0; 4], 0.0);
            for y in 0..height {
                let down = share(y, ty, height, to.1);
                for x in 0..width {
                    let weight = down * share(x, tx, width, to.0);
                    area += weight;
                    let pixel = &from[(y * width + x) * 4..][..4];
                    let alpha = f64::from(pixel[3]) / 255.0;
                    for (sum, level) in sums.iter_mut().zip(&pixel[..3]) {
                        *sum += weight * alpha * f64::from(*level);
                    }
                    sums[3] += weight * f64::from(pixel[3]);
                }
            }
            out.extend(sums.map(|sum| (sum / area).round() as u8));
        }
    }
    out
}

#[test]
fn scaled_pictures_are_the_mean_of_their_areas() {
    let size = (37, 23);
    let data = noise(37 * 23 * 4);
    let file = png((37, 23), 4, &data);
    for ask in [(36, 23), (20, 20), (11, 7), (3, 40), (1, 1)] {
        let image = decode(&file, DecodeAsk::new(ask.0, ask.1)).expect("decodes");
        let to = (image.width_px() as usize, image.height_px() as usize);
        let expected = scaled(&data, size, to);
        // Colours are rounded once before they are premultiplied again.
        assert!(furthest(image.pixels(), &expected) <= 1, "{ask:?}");
    }
}

#[test]
fn a_transparent_edge_keeps_no_dark_rim() {
    // An opaque white pixel beside a clear black one: half as opaque, and white.
    let file = png((2, 1), 4, &[255, 255, 255, 255, 0, 0, 0, 0]);
    let image = decode(&file, DecodeAsk::new(1, 1)).expect("decodes");
    assert_eq!(image.pixels(), [128; 4]);
}

#[test]
fn reduced_jpegs_are_the_mean_of_their_blocks() {
    // At an eighth of its size each block is one pixel; at the steps between, still flat.
    let color = |x: usize, y: usize| [x as u8 * 50, y as u8 * 50, 90];
    for scans in [Scans::Together, Scans::Apart, Scans::Progressive] {
        let file = jpeg((32, 40), scans, color);
        for eighths in 1..8 {
            let ask = DecodeAsk::new(4 * eighths, 5 * eighths);
            let image = decode(&file, ask).expect("decodes");
            assert_eq!(sides(&image), (4 * eighths, 5 * eighths));
            let (width, step) = (4 * eighths as usize, eighths as usize);
            for (index, pixel) in image.pixels().chunks(4).enumerate() {
                let [red, green, blue] = color(index % width / step, index / width / step);
                let expected = [red, green, blue, 255];
                assert!(
                    furthest(pixel, &expected) <= 1,
                    "{scans:?} at {eighths}/8, pixel {index}: {pixel:?}, not {expected:?}"
                );
            }
        }
    }
}

#[test]
fn a_profile_converts_each_format() {
    let profile = super::color::display_p3();
    // Pure red under Display P3 clips to sRGB's red; its green has the same end.
    let rgb = [255, 0, 0, 0, 255, 0];
    let mut icc = b"ICC_PROFILE\0\x01\x01".to_vec();
    icc.extend(&profile);
    let segments = [ADOBE_PLAIN, (0xe2, &icc[..])];
    let jpeg = Jpeg {
        sides: (16, 8),
        components: &[(1, 1); 3],
        scans: Scans::Together,
        segments: &segments,
    }
    .file(|component, x, _| rgb[x * 3 + component]);
    let mut packed = b"P3\0\0".to_vec();
    packed.extend(stored_zlib(&profile));
    let png = png_of(&[
        (b"IHDR", &ihdr((2, 1), 8, 2, false)),
        (b"iCCP", &packed),
        (b"IDAT", &stored_zlib(&unfiltered(&rgb, 6))),
    ]);
    let data = webp_chunk(&webp((2, 1), WebPKind::Lossless, &rgb), b"VP8L");
    let webp = riff(&[
        (b"VP8X", &vp8x(0x20, (2, 1))),
        (b"ICCP", &profile),
        (b"VP8L", &data),
    ]);
    // Half levels show that the profile is read at all: they move, where the ends only clip.
    for (name, file) in [("jpeg", &jpeg), ("png", &png), ("webp", &webp)] {
        let image = decode(file, whole()).expect("decodes");
        assert_eq!(image.pixels()[..4], [255, 0, 0, 255], "{name}");
    }
    let dull = [128, 64, 64, 255];
    let png = png_of(&[
        (b"IHDR", &ihdr((1, 1), 8, 2, false)),
        (b"iCCP", &packed),
        (b"IDAT", &stored_zlib(&[0, 128, 64, 64])),
    ]);
    let image = decode(&png, whole()).expect("decodes");
    assert_ne!(image.pixels(), dull, "the profile is not ignored");
}

#[test]
fn chunks_that_make_no_picture_are_stepped_over() {
    // Text that would unpack to 200 MB, an animation, and a chunk nobody knows.
    let mut text = b"Comment\0\0".to_vec();
    text.extend(super::files::zeros_zlib(1 << 20));
    let rows = stored_zlib(&unfiltered(&[50, 60], 2));
    let file = png_of(&[
        (b"IHDR", &ihdr((2, 1), 8, 0, false)),
        (b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]),
        (b"fcTL", &[0xff; 26]),
        (b"zTXt", &text),
        (b"abCd", &[1, 2, 3]),
        (b"IDAT", &rows),
        (b"fdAT", &[0; 9]),
    ]);
    let image = decode(&file, whole()).expect("decodes");
    assert_eq!(image.pixels(), [50, 50, 50, 255, 60, 60, 60, 255]);
}

#[test]
fn a_jpeg_sampled_in_an_odd_way_decodes() {
    // Three rows of brightness for one of colour, and colour finer than brightness.
    for components in [[(1, 3), (1, 1), (1, 1)], [(1, 1), (2, 2), (4, 1)]] {
        let file = Jpeg {
            sides: (33, 50),
            components: &components,
            scans: Scans::Together,
            segments: &[],
        }
        .file(|component, _, _| if component == 0 { 77 } else { 128 });
        for ask in [whole(), DecodeAsk::new(9, 9)] {
            // Some of these are refused; none may end the decode in another way.
            if let Ok(image) = decode(&file, ask) {
                assert!(image.is_opaque());
            }
        }
    }
}
