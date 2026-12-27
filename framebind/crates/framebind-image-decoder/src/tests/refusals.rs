//! Files that are refused, each with its word: cut ones, ones whose container was mended after the
//! cut, other formats, sides that are none or too many, and the crafted files that made the
//! packages panic or take memory. The error is the port's own and holds nothing of the file.

use framebind_core::image::{DecodeAsk, ImageDecoder, ImageError, MAX_ENCODED_IMAGE_BYTES};
use framebind_core::plugin::CancelToken;

use super::files::{
    ADOBE_PLAIN, GifFrame, Jpeg, Scans, WebPKind, anmf, gif, ihdr, jpeg, lossless_head, noise, png,
    png_chunk, png_of, riff, stored_zlib, unfiltered, vp8x, webp, webp_chunk,
};
use super::{decode, header, whole};
use crate::RustDecoder;

/// A whole file of each format and kind, large enough to be cut in many places.
pub(super) fn whole_files() -> Vec<(&'static str, Vec<u8>)> {
    let color = |x: usize, y: usize| [x as u8 * 9, y as u8 * 9, (x * y) as u8];
    let numbers: Vec<u8> = noise(40 * 30).iter().map(|level| level % 4).collect();
    let frame = GifFrame {
        place: (0, 0),
        sides: (40, 30),
        numbers: &numbers,
        transparent: None,
        interlaced: false,
    };
    let interlaced = GifFrame {
        interlaced: true,
        ..frame
    };
    let palette = [0, 0, 0, 90, 90, 90, 180, 180, 180, 255, 255, 255];
    let rgba = noise(40 * 30 * 4);
    let rows = super::files::interlaced_rows((40, 30), 4, &rgba);
    vec![
        ("png", png((40, 30), 4, &rgba)),
        (
            "interlaced png",
            png_of(&[
                (b"IHDR", &ihdr((40, 30), 8, 6, true)),
                (b"IDAT", &stored_zlib(&rows)),
            ]),
        ),
        ("jpeg", jpeg((200, 150), Scans::Together, color)),
        ("jpeg in scans", jpeg((200, 150), Scans::Apart, color)),
        (
            "progressive jpeg",
            jpeg((200, 150), Scans::Progressive, color),
        ),
        ("lossless webp", webp((40, 30), WebPKind::Lossless, &rgba)),
        (
            "lossy webp",
            webp((40, 30), WebPKind::Lossy, &noise(40 * 30 * 3)),
        ),
        ("lossy webp, alpha", webp((40, 30), WebPKind::Lossy, &rgba)),
        ("gif", gif((40, 30), &palette, &[frame])),
        ("interlaced gif", gif((40, 30), &palette, &[interlaced])),
    ]
}

#[test]
fn an_empty_file_is_refused() {
    assert_eq!(decode(&[], whole()).err(), Some(ImageError::Malformed));
    assert_eq!(header(&[]), Err(ImageError::Malformed));
}

#[test]
fn a_file_past_the_byte_cap_is_refused() {
    let mut long = png((1, 1), 1, &[0]);
    long.resize(MAX_ENCODED_IMAGE_BYTES + 1, 0);
    assert_eq!(decode(&long, whole()).err(), Some(ImageError::TooLarge));
    assert_eq!(header(&long), Err(ImageError::TooLarge));
}

#[test]
fn a_cut_file_is_refused() {
    for (name, file) in whole_files() {
        decode(&file, whole()).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        // From the first byte that names the format on.
        let cuts = (12..file.len())
            .step_by(64)
            .chain(file.len() - 32..file.len());
        for cut in cuts {
            let refused = Some(ImageError::Malformed);
            assert_eq!(
                decode(&file[..cut], whole()).err(),
                refused,
                "{name} cut at {cut} of {}",
                file.len()
            );
            assert_eq!(header(&file[..cut]).err(), refused, "{name}, header");
        }
    }
}

#[test]
fn a_gif_without_its_last_row_is_refused() {
    // A frame of 29 rows that says it has 30.
    let numbers = [1; 40 * 29];
    for interlaced in [false, true] {
        let frame = GifFrame {
            place: (0, 0),
            sides: (40, 29),
            numbers: &numbers,
            transparent: None,
            interlaced,
        };
        let mut file = gif((40, 30), &[7; 6], &[frame]);
        assert!(decode(&file, whole()).is_ok());
        let frame = file.iter().position(|&mark| mark == 0x2c).expect("one");
        file[frame + 7] = 30;
        assert_eq!(decode(&file, whole()).err(), Some(ImageError::Malformed));
    }
}

/// The file with its picture data cut to `keep` bytes and its container made whole again, as a file
/// crafted to pass the walk is.
fn mended(name: &str, file: &[u8], keep: usize) -> Vec<u8> {
    if name.contains("png") {
        let idat = file
            .windows(4)
            .position(|kind| kind == b"IDAT")
            .expect("one");
        let mut cut = file[..idat - 4].to_vec();
        cut.extend(png_chunk(b"IDAT", &file[idat + 4..][..keep]));
        cut.extend(png_chunk(b"IEND", &[]));
        cut
    } else if name.contains("jpeg") {
        let scan = file
            .windows(2)
            .position(|kind| kind == [0xff, 0xda])
            .expect("one");
        let head = usize::from(u16::from_be_bytes([file[scan + 2], file[scan + 3]]));
        let mut cut = file[..scan + 2 + head + keep].to_vec();
        cut.extend([0xff, 0xd9]);
        cut
    } else if name.contains("webp") {
        let kind: &[u8; 4] = if name.contains("lossless") {
            b"VP8L"
        } else {
            b"VP8 "
        };
        let data = webp_chunk(file, kind);
        if name.contains("alpha") {
            let alpha = webp_chunk(file, b"ALPH");
            riff(&[
                (b"VP8X", &vp8x(0x10, (40, 30))),
                (b"ALPH", &alpha),
                (kind, &data[..keep]),
            ])
        } else {
            riff(&[(kind, &data[..keep])])
        }
    } else {
        // The frame's data comes in blocks of up to 255 bytes: whole ones are kept.
        let start = 13 + 12 + 8 + 11;
        let start = if file[13 + 12] == 0x21 {
            start
        } else {
            start - 8
        };
        let mut cut = file[..start].to_vec();
        let mut at = start;
        while at - start < keep {
            let block = usize::from(file[at]) + 1;
            cut.extend(&file[at..at + block]);
            at += block;
        }
        cut.extend([0, 0x3b]);
        cut
    }
}

#[test]
fn cut_pictures_in_a_whole_container_are_refused() {
    for (name, file) in whole_files() {
        let most = match name {
            // The one that is shown: see the next test.
            "progressive jpeg" => continue,
            "jpeg" | "jpeg in scans" => 200,
            // Its data is two blocks, and whole blocks are kept.
            "gif" | "interlaced gif" => 240,
            _ => 300,
        };
        for keep in (0..most).step_by(20) {
            let cut = mended(name, &file, keep);
            assert_eq!(
                decode(&cut, whole()).err(),
                Some(ImageError::Malformed),
                "{name} with {keep} bytes of its data"
            );
        }
    }
}

#[test]
fn a_mended_progressive_jpeg_is_shown_unfinished() {
    // Its scans refine the whole picture, so a file with fewer of them is a whole one of a rougher
    // picture. The package does not tell a scan that ended early from one that is missing, and
    // neither do the systems' decoders: what was read is shown. A file cut in transfer has no end
    // mark and is refused by the walk.
    let color = |x: usize, y: usize| [x as u8 * 9, y as u8 * 9, 50];
    let file = jpeg((200, 150), Scans::Progressive, color);
    for keep in [0, 20, 200] {
        let image = decode(&mended("jpeg", &file, keep), whole()).expect("decodes");
        assert_eq!((image.width_px(), image.height_px()), (200, 150));
    }
}

#[test]
fn a_damaged_png_is_refused() {
    let file = png((40, 30), 4, &noise(4800));
    let idat = file
        .windows(4)
        .position(|kind| kind == b"IDAT")
        .expect("one");
    // In the data, in the checksum of the data, and in that of the end chunk. The last two come
    // after the last row.
    for at in [idat + 100, file.len() - 14, file.len() - 1] {
        let mut damaged = file.clone();
        damaged[at] ^= 1;
        assert_eq!(
            decode(&damaged, whole()).err(),
            Some(ImageError::Malformed),
            "byte {at} of {}",
            file.len()
        );
    }
}

#[test]
fn an_unknown_format_is_unsupported() {
    for file in [
        &b"not a picture at all"[..],
        b"%PDF-1.7 rest of a file",
        b"II*\0\x08\0\0\0rest",
        b"RIFF\x04\0\0\0WAVE",
    ] {
        assert_eq!(decode(file, whole()).err(), Some(ImageError::Unsupported));
        assert_eq!(header(file), Err(ImageError::Unsupported));
    }
}

#[test]
fn heif_avif_and_bmp_are_unsupported() {
    macro_rules! apple_picture {
        ($name:literal) => {
            &include_bytes!(concat!(
                "../../../framebind-apple/src/image_decoder/fixtures/",
                $name
            ))[..]
        };
    }
    for file in [
        apple_picture!("opaque.heic"),
        apple_picture!("opaque.avif"),
        apple_picture!("opaque.bmp"),
        apple_picture!("sequence.heics"),
    ] {
        assert_eq!(decode(file, whole()).err(), Some(ImageError::Unsupported));
        assert_eq!(header(file), Err(ImageError::Unsupported));
    }
}

/// A JPEG whose frame header has this marker and this many bits a sample.
fn jpeg_of_kind(marker: u8, depth: u8) -> Vec<u8> {
    let mut file = jpeg((16, 16), Scans::Together, |_, _| [1, 2, 3]);
    let frame = file
        .windows(2)
        .position(|kind| kind == [0xff, 0xc0])
        .expect("one");
    file[frame + 1] = marker;
    file[frame + 4] = depth;
    file
}

#[test]
fn a_jpeg_kind_not_read_is_unsupported() {
    // Lossless, arithmetic codes (sequential, progressive, lossless), and 12 bits a sample.
    for (marker, depth) in [(0xc3, 8), (0xc9, 8), (0xca, 8), (0xcb, 8), (0xc1, 12)] {
        let file = jpeg_of_kind(marker, depth);
        let word = decode(&file, whole()).err();
        // A lossless frame's scan header has numbers of its own, which these files do not have.
        let expected = if matches!(marker, 0xc3 | 0xcb) {
            ImageError::Malformed
        } else {
            ImageError::Unsupported
        };
        assert_eq!(word, Some(expected), "marker {marker:#x}, {depth} bits");
    }
    // One with the numbers a lossless scan has: predictor 1 and nothing after it.
    let mut file = jpeg_of_kind(0xc3, 8);
    let scan = file
        .windows(2)
        .position(|kind| kind == [0xff, 0xda])
        .expect("one");
    file[scan + 11] = 1;
    file[scan + 12] = 0;
    assert_eq!(decode(&file, whole()).err(), Some(ImageError::Unsupported));
}

/// A file of each format whose header names these sides and whose data is for others.
fn files_that_claim(width: u32, height: u32) -> Vec<(&'static str, Vec<u8>)> {
    let rows = stored_zlib(&[0; 64]);
    let mut files = vec![(
        "png",
        png_of(&[
            (b"IHDR", &ihdr((width, height), 8, 6, false)),
            (b"IDAT", &rows),
        ]),
    )];
    if let (Ok(width), Ok(height)) = (u16::try_from(width), u16::try_from(height)) {
        let mut jpeg = jpeg((16, 16), Scans::Together, |_, _| [1, 2, 3]);
        let frame = jpeg
            .windows(2)
            .position(|kind| kind == [0xff, 0xc0])
            .expect("one");
        jpeg[frame + 5..frame + 7].copy_from_slice(&height.to_be_bytes());
        jpeg[frame + 7..frame + 9].copy_from_slice(&width.to_be_bytes());
        files.push(("jpeg", jpeg));
        let mut gif = gif(
            (2, 2),
            &[0; 6],
            &[GifFrame {
                place: (0, 0),
                sides: (2, 2),
                numbers: &[0; 4],
                transparent: None,
                interlaced: false,
            }],
        );
        gif[6..8].copy_from_slice(&width.to_le_bytes());
        gif[8..10].copy_from_slice(&height.to_le_bytes());
        files.push(("gif", gif));
    }
    if width > 0 && height > 0 {
        // A frame of one pixel on a canvas of these sides.
        let data = lossless_head((1, 1), false).bytes;
        let frame = anmf((0, 0), (1, 1), &[(b"VP8L", &data)]);
        files.push((
            "webp",
            riff(&[(b"VP8X", &vp8x(2, (width, height))), (b"ANMF", &frame)]),
        ));
    }
    files
}

#[test]
fn zero_sides_are_refused() {
    for (width, height) in [(0, 10), (10, 0), (0, 0)] {
        for (name, file) in files_that_claim(width, height) {
            let refused = Some(ImageError::Malformed);
            assert_eq!(header(&file).err(), refused, "{name} {width} by {height}");
            assert_eq!(decode(&file, whole()).err(), refused, "{name}");
        }
    }
    // The sides inside a lossy WebP's own data, and those of a GIF's frame.
    let mut data = webp_chunk(&webp((9, 9), WebPKind::Lossy, &[7; 243]), b"VP8 ");
    data[6..8].copy_from_slice(&[0, 0]);
    let file = riff(&[(b"VP8 ", &data)]);
    assert_eq!(decode(&file, whole()).err(), Some(ImageError::Malformed));
    let mut file = files_that_claim(2, 2).swap_remove(2).1;
    let frame = file.iter().position(|&mark| mark == 0x2c).expect("one");
    for side in [5, 7] {
        file[frame + side] = 0;
        assert_eq!(decode(&file, whole()).err(), Some(ImageError::Malformed));
        file[frame + side] = 2;
    }
}

#[test]
fn sides_past_the_cap_are_refused_before_decoding() {
    for (width, height) in [(32_769, 1), (1, 32_769), (65_535, 65_535), (12_000, 9_001)] {
        for (name, file) in files_that_claim(width, height) {
            let refused = Some(ImageError::TooManyPixels);
            assert_eq!(header(&file).err(), refused, "{name} {width} by {height}");
            let small = DecodeAsk::new(64, 64);
            assert_eq!(decode(&file, small).err(), refused, "{name}");
        }
    }
    let widest = u32::MAX;
    let file = png_of(&[(b"IHDR", &ihdr((widest, widest), 8, 6, false))]);
    assert_eq!(header(&file), Err(ImageError::TooManyPixels));
    // The largest sides a source may have are read.
    for (name, file) in files_that_claim(12_000, 9_000) {
        assert_eq!(header(&file), Ok((12_000, 9_000)), "{name}");
    }
}

#[test]
fn a_gif_frame_past_the_cap_is_refused() {
    let mut file = files_that_claim(2, 2).swap_remove(2).1;
    let frame = file.iter().position(|&mark| mark == 0x2c).expect("one");
    file[frame + 5..frame + 9].copy_from_slice(&[0xff; 4]);
    assert_eq!(header(&file), Ok((2, 2)));
    assert_eq!(
        decode(&file, whole()).err(),
        Some(ImageError::TooManyPixels)
    );
}

#[test]
fn a_webp_whose_sides_disagree_is_refused() {
    // The package makes its planes from the inner sides before it compares them.
    let small = webp_chunk(&webp((16, 16), WebPKind::Lossy, &[7; 768]), b"VP8 ");
    let mut large = small.clone();
    large[6..10].copy_from_slice(&[0xff, 0x3f, 0xff, 0x3f]);
    let lossless = webp_chunk(&webp((16, 16), WebPKind::Lossless, &[7; 768]), b"VP8L");
    let alpha = [0u8; 257];
    let still = |data: &[u8]| riff(&[(b"VP8X", &vp8x(0, (16, 16))), (b"VP8 ", data)]);
    let frame = |place, sides, data: &[u8]| {
        let frame = anmf(place, sides, &[(b"ALPH", &alpha), (b"VP8 ", data)]);
        riff(&[(b"VP8X", &vp8x(2, (20, 20))), (b"ANMF", &frame)])
    };
    assert!(decode(&still(&small), whole()).is_ok());
    assert!(decode(&frame((4, 4), (16, 16), &small), whole()).is_ok());
    for (name, file) in [
        ("a still picture larger than its canvas", still(&large)),
        (
            "a frame's picture larger than it",
            frame((0, 0), (16, 16), &large),
        ),
        (
            "a frame larger than its picture",
            frame((0, 0), (17, 16), &small),
        ),
        ("a frame past its canvas", frame((6, 0), (16, 16), &small)),
        (
            "a lossless picture on another canvas",
            riff(&[(b"VP8X", &vp8x(0, (16, 17))), (b"VP8L", &lossless)]),
        ),
    ] {
        assert_eq!(
            decode(&file, whole()).err(),
            Some(ImageError::Malformed),
            "{name}"
        );
    }
}

#[test]
fn a_file_without_a_picture_is_refused() {
    let palette = [0; 6];
    for (name, file) in [
        ("png", png_of(&[(b"IHDR", &ihdr((2, 2), 8, 0, false))])),
        ("png without a header", png_of(&[(b"IDAT", &[0; 9])])),
        ("gif", gif((2, 2), &palette, &[])),
        ("webp", riff(&[(b"VP8X", &vp8x(0, (2, 2)))])),
        (
            "webp with only alpha",
            riff(&[(b"VP8X", &vp8x(0x10, (2, 2))), (b"ALPH", &[0; 5])]),
        ),
        ("webp with no frame", riff(&[(b"VP8X", &vp8x(2, (2, 2)))])),
        ("webp with nothing", riff(&[])),
        ("jpeg", vec![0xff, 0xd8, 0xff, 0xd9]),
    ] {
        assert_eq!(
            decode(&file, whole()).err(),
            Some(ImageError::Malformed),
            "{name}"
        );
    }
}

#[test]
fn a_png_with_a_wrong_palette_is_refused() {
    let rows = stored_zlib(&unfiltered(&[0, 1, 2, 255], 2));
    let header = ihdr((2, 2), 8, 3, false);
    let no_palette = png_of(&[(b"IHDR", &header), (b"IDAT", &rows)]);
    assert_eq!(
        decode(&no_palette, whole()).err(),
        Some(ImageError::Malformed)
    );
    // More colours than 256, one byte short of a colour, and a transparency longer than the
    // palette: the package has panicked on the first and the last.
    for (colors, clear) in [(774, 0), (2, 1), (6, 200), (3, 256)] {
        let (colors, clear) = (vec![9; colors], vec![0; clear]);
        let mut chunks: Vec<(&[u8; 4], &[u8])> = vec![(b"IHDR", &header), (b"PLTE", &colors)];
        if !clear.is_empty() {
            chunks.push((b"tRNS", &clear));
        }
        chunks.push((b"IDAT", &rows));
        // Refused or decoded: an answer, whichever it is.
        let _ = decode(&png_of(&chunks), whole());
    }
}

#[test]
fn a_second_jpeg_frame_is_refused() {
    // Between two scans, a frame header that names other sides than the buffers were made for.
    let color = |x: usize, y: usize| [x as u8, y as u8, 9];
    let file = jpeg((64, 64), Scans::Apart, color);
    let scans: Vec<usize> = file
        .windows(2)
        .enumerate()
        .filter(|(_, kind)| *kind == [0xff, 0xda])
        .map(|(at, _)| at)
        .collect();
    let mut twice = file[..scans[1]].to_vec();
    twice.extend([0xff, 0xc0, 0, 17, 8, 0x20, 0, 0x20, 0, 3]);
    twice.extend([1, 0x44, 0, 2, 0x44, 0, 3, 0x44, 0]);
    twice.extend(&file[scans[1]..]);
    assert_eq!(decode(&twice, whole()).err(), Some(ImageError::Malformed));
}

#[test]
fn errors_hold_no_bytes() {
    // The port's error is a word without a value, and the decoder shows nothing of itself.
    assert_eq!(size_of::<ImageError>(), 1);
    assert_eq!(format!("{:?}", RustDecoder::new()), "RustDecoder");
    let marker = b"secret marker";
    let mut file = png((4, 4), 1, &[1; 16]);
    file.extend(marker);
    file[60] ^= 1;
    let error = RustDecoder::new()
        .decode(&file, whole(), &CancelToken::new())
        .expect_err("damaged");
    assert_eq!(
        format!("{error:?}: {error}"),
        "Malformed: the image or its path is malformed"
    );
}

#[test]
fn the_crate_never_logs() {
    fn visit(folder: &std::path::Path, seen: &mut u32) {
        for entry in std::fs::read_dir(folder).expect("the sources") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                if !path.ends_with("tests") {
                    visit(&path, seen);
                }
                continue;
            }
            *seen += 1;
            let source = std::fs::read_to_string(&path).expect("a source");
            for word in [
                "print", "dbg!", "log::", "stderr", "stdout", "std::fs", "std::env",
            ] {
                assert!(!source.contains(word), "{}: {word}", path.display());
            }
        }
    }
    let mut seen = 0;
    visit(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut seen,
    );
    assert!(seen > 8, "the sources were read: {seen}");
}

#[test]
fn cmyk_and_cut_profiles_are_ignored() {
    let mut profile = super::color::display_p3();
    let file = |profile: &[u8]| {
        let mut icc = b"ICC_PROFILE\0\x01\x01".to_vec();
        icc.extend(profile);
        Jpeg {
            sides: (8, 8),
            components: &[(1, 1); 3],
            scans: Scans::Together,
            segments: &[ADOBE_PLAIN, (0xe2, &icc)],
        }
        .file(|_, _, _| 100)
    };
    let read = decode(&file(&profile), whole()).expect("decodes");
    let cut = decode(&file(&profile[..200]), whole()).expect("decodes");
    profile[16..20].copy_from_slice(b"CMYK");
    let ink = decode(&file(&profile), whole()).expect("decodes");
    assert_eq!(
        read.pixels()[..4],
        [100, 100, 100, 255],
        "grey is grey in both"
    );
    assert_eq!(cut.pixels(), ink.pixels());
}
