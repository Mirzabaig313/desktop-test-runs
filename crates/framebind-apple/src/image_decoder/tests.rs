//! The ImageIO decoder on the Mac host: real decodes of small pictures made here or kept in
//! `fixtures/` (`opaque.jpg`, an 8 by 8 grey JPEG; `rotated.jpg`, a 16 by 8 JPEG whose left half
//! is red and right half blue, with the EXIF orientation 6, a quarter turn clockwise;
//! `opaque.gif`, `.bmp`, `.heic`, `.avif` and `.webp`, the same grey picture in each offered format,
//! the first four written by `sips`, the WebP by `cwebp -lossless`; `sequence.heics`, an image
//! sequence `sips` wrote from it), and the constants and layouts against the SDK's headers.

use std::mem::{offset_of, size_of};

use framebind_core::image::{DecodeAsk, ImageDecoder, ImageError, MAX_SOURCE_SIDE_PX};
use framebind_core::plugin::CancelToken;

use super::bindings::{
    ALPHA_NONE, ALPHA_NONE_SKIP_FIRST, ALPHA_NONE_SKIP_LAST, ALPHA_PREMULTIPLIED_LAST,
    BITMAP_PREMULTIPLIED_RGBA, CGRect, IMAGE_STATUS_COMPLETE, IMAGE_STATUS_UNKNOWN_TYPE,
};
use super::whole::{Format, check_whole};
use super::{AppleDecoder, probe, thumbnail_sides};
use crate::test_support::in_own_process;

const OPAQUE_JPEG: &[u8] = include_bytes!("fixtures/opaque.jpg");
const ROTATED_JPEG: &[u8] = include_bytes!("fixtures/rotated.jpg");
/// The grey 8 by 8 picture in each offered format but PNG and JPEG.
const OFFERED: [(&str, &[u8]); 5] = [
    ("gif", include_bytes!("fixtures/opaque.gif")),
    ("bmp", include_bytes!("fixtures/opaque.bmp")),
    ("heic", include_bytes!("fixtures/opaque.heic")),
    ("avif", include_bytes!("fixtures/opaque.avif")),
    ("webp", include_bytes!("fixtures/opaque.webp")),
];
const SEQUENCE_HEICS: &[u8] = include_bytes!("fixtures/sequence.heics");

/// A PNG of `width` by `height` RGBA pixels (8 bits a channel, rows top first), marked sRGB,
/// its image data in stored (uncompressed) deflate blocks.
pub(crate) fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row = width as usize * 4;
    let mut raw = Vec::with_capacity((row + 1) * height as usize);
    for line in rgba.chunks(row) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"sRGB", &[0]);
    chunk(&mut out, b"IDAT", &stored_zlib(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn stored_zlib(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = data.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        out.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// The 2 by 2 picture of `a_png_decodes_premultiplied_srgb`: opaque red, half-transparent
/// green, clear blue, opaque white.
fn four_pixels() -> Vec<u8> {
    png(
        2,
        2,
        &[
            255, 0, 0, 255, 0, 255, 0, 128, //
            0, 0, 255, 0, 255, 255, 255, 255,
        ],
    )
}

fn big_ask() -> DecodeAsk {
    DecodeAsk::new(4_096, 4_096)
}

fn decode(
    encoded: &[u8],
    ask: DecodeAsk,
) -> Result<framebind_core::image::DecodedImage, ImageError> {
    AppleDecoder.decode(encoded, ask, &CancelToken::new())
}

#[test]
fn a_png_decodes_premultiplied_srgb() {
    let image = decode(&four_pixels(), big_ask()).expect("decodes");
    assert_eq!((image.width_px(), image.height_px()), (2, 2));
    assert!(!image.is_opaque());
    assert_eq!(
        image.pixels(),
        &[
            255, 0, 0, 255, 0, 128, 0, 128, //
            0, 0, 0, 0, 255, 255, 255, 255,
        ]
    );
}

#[test]
fn the_alpha_enum_matches_the_header() {
    assert_eq!(ALPHA_NONE, 0);
    assert_eq!(ALPHA_PREMULTIPLIED_LAST, 1);
    assert_eq!(ALPHA_NONE_SKIP_LAST, 5);
    assert_eq!(ALPHA_NONE_SKIP_FIRST, 6);
    assert_eq!(BITMAP_PREMULTIPLIED_RGBA, 0x4001);
    assert_eq!(IMAGE_STATUS_COMPLETE, 0);
    assert_eq!(IMAGE_STATUS_UNKNOWN_TYPE, -3);
}

#[test]
fn cg_rect_has_the_header_layout() {
    assert_eq!(size_of::<CGRect>(), 32);
    assert_eq!(offset_of!(CGRect, x), 0);
    assert_eq!(offset_of!(CGRect, y), 8);
    assert_eq!(offset_of!(CGRect, width), 16);
    assert_eq!(offset_of!(CGRect, height), 24);
}

#[test]
fn an_opaque_jpeg_is_marked_opaque() {
    let image = decode(OPAQUE_JPEG, big_ask()).expect("decodes");
    assert_eq!((image.width_px(), image.height_px()), (8, 8));
    assert!(image.is_opaque());
    assert!(image.pixels().chunks(4).all(|p| p[3] == 255));
}

#[test]
fn sides_past_the_cap_are_refused_before_decoding() {
    let wide = MAX_SOURCE_SIDE_PX + 1;
    let encoded = png(wide, 1, &vec![200; wide as usize * 4]);
    probe::reset();
    assert_eq!(
        decode(&encoded, DecodeAsk::new(64, 64)).err(),
        Some(ImageError::TooManyPixels)
    );
    assert_eq!(
        AppleDecoder.header(&encoded, &CancelToken::new()).err(),
        Some(ImageError::TooManyPixels)
    );
    assert_eq!(probe::thumbnails(), 0, "no thumbnail was made");
    assert_eq!(probe::buffers(), 0, "no pixel buffer was made");
}

#[test]
fn a_truncated_file_is_refused() {
    // ImageIO answers a truncated file's status as complete and decodes what it has, so every
    // cut is refused before ImageIO reads it.
    let whole = png(64, 64, &[90; 64 * 64 * 4]);
    probe::reset();
    for cut in [
        8,
        30,
        whole.len() / 3,
        whole.len() / 2,
        whole.len() - 12,
        whole.len() - 1,
    ] {
        assert_eq!(
            decode(&whole[..cut], big_ask()).err(),
            Some(ImageError::Malformed),
            "a PNG cut at {cut} of {}",
            whole.len()
        );
    }
    assert_eq!(probe::made(), 0, "no object was made for a cut file");
}

#[test]
fn a_truncated_jpeg_is_refused_before_decoding() {
    probe::reset();
    for cut in [
        2,
        40,
        OPAQUE_JPEG.len() / 2,
        OPAQUE_JPEG.len() - 2,
        OPAQUE_JPEG.len() - 1,
    ] {
        assert_eq!(
            decode(&OPAQUE_JPEG[..cut], big_ask()).err(),
            Some(ImageError::Malformed),
            "a JPEG cut at {cut}"
        );
    }
    assert_eq!(probe::thumbnails(), 0, "refused before a thumbnail");
    assert_eq!(probe::made(), 0, "no object was made for a cut file");
}

#[test]
fn a_whole_container_passes_its_check() {
    assert_eq!(check_whole(&four_pixels()), Ok(Format::Png));
    assert_eq!(check_whole(OPAQUE_JPEG), Ok(Format::Jpeg));
    assert_eq!(check_whole(ROTATED_JPEG), Ok(Format::Jpeg));
    let mut trailing = OPAQUE_JPEG.to_vec();
    trailing.extend_from_slice(b"data a camera appends after the picture");
    assert_eq!(
        check_whole(&trailing),
        Ok(Format::Jpeg),
        "bytes after a JPEG's end are kept"
    );
    assert_eq!(check_whole(&riff(b"WEBP", 20, 28)), Ok(Format::WebP));
    let heif = boxes(&[(b"ftyp", 24), (b"meta", 40), (b"mdat", 16)]);
    assert_eq!(check_whole(&heif), Ok(Format::Boxes));
    assert_eq!(
        check_whole(b"GIF89a\x01\x00\x01\x00\x00\x00\x00;"),
        Ok(Format::Gif)
    );
    assert_eq!(check_whole(&bmp(30, 30)), Ok(Format::Bmp));
}

#[test]
fn a_cut_container_fails_its_check() {
    assert_eq!(
        check_whole(&riff(b"WEBP", 100, 28)),
        Err(ImageError::Malformed)
    );
    assert_eq!(
        check_whole(&riff(b"WEBP", 20, 10)),
        Err(ImageError::Malformed)
    );
    let cut_box = boxes(&[(b"ftyp", 24), (b"mdat", 400)]);
    assert_eq!(check_whole(&cut_box[..60]), Err(ImageError::Malformed));
    assert_eq!(
        check_whole(b"GIF89a\x01\x00\x01\x00\x00\x00"),
        Err(ImageError::Malformed)
    );
    assert_eq!(check_whole(&bmp(300, 30)), Err(ImageError::Malformed));
    let mut no_end = four_pixels();
    no_end.truncate(no_end.len() - 12);
    assert_eq!(check_whole(&no_end), Err(ImageError::Malformed), "no IEND");
    let mut long_chunk = four_pixels();
    long_chunk[33..37].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(
        check_whole(&long_chunk),
        Err(ImageError::Malformed),
        "a chunk past the end"
    );
}

#[test]
fn an_unchecked_format_is_unsupported() {
    // TIFF, PDF and the other formats ImageIO reads are not offered to it.
    assert_eq!(
        check_whole(b"II*\x00\x08\x00\x00\x00rest"),
        Err(ImageError::Unsupported)
    );
    assert_eq!(
        decode(b"%PDF-1.7 rest of a file", big_ask()).err(),
        Some(ImageError::Unsupported)
    );
}

/// A RIFF file of `form` whose header claims `claimed` bytes after its first 8, `len` long.
fn riff(form: &[u8; 4], claimed: u32, len: usize) -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&claimed.to_le_bytes());
    out.extend_from_slice(form);
    out.resize(len, 0);
    out
}

/// An ISO base media file of top-level boxes, each `(type, size)`.
fn boxes(list: &[(&[u8; 4], u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    for &(kind, size) in list {
        let start = out.len();
        out.extend_from_slice(&size.to_be_bytes());
        out.extend_from_slice(kind);
        if kind == b"ftyp" {
            out.extend_from_slice(b"heic");
        }
        out.resize(start + size as usize, 0);
    }
    out
}

/// A BMP whose header claims `claimed` bytes, `len` long.
fn bmp(claimed: u32, len: usize) -> Vec<u8> {
    let mut out = b"BM".to_vec();
    out.extend_from_slice(&claimed.to_le_bytes());
    out.resize(len, 0);
    out
}

#[test]
fn unknown_bytes_are_unsupported() {
    assert_eq!(
        decode(b"not a picture at all", big_ask()).err(),
        Some(ImageError::Unsupported)
    );
    assert_eq!(decode(&[], big_ask()).err(), Some(ImageError::Malformed));
}

#[test]
fn every_offered_format_decodes_opaque() {
    for (name, encoded) in OFFERED {
        let image = decode(encoded, big_ask()).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert_eq!((image.width_px(), image.height_px()), (8, 8), "{name}");
        assert!(image.pixels().chunks(4).all(|p| p[3] == 255), "{name}");
        assert!(
            image.is_opaque(),
            "{name}: an opaque source is marked opaque"
        );
    }
}

#[test]
fn an_image_sequence_is_unsupported() {
    // `public.heics` passes the box walk but is not an offered type: ImageIO's sequence reader
    // is kept away from outside bytes.
    assert_eq!(check_whole(SEQUENCE_HEICS).map(|_| ()), Ok(()));
    assert_eq!(
        decode(SEQUENCE_HEICS, big_ask()).err(),
        Some(ImageError::Unsupported)
    );
}

#[test]
fn a_gif_cut_at_a_trailer_byte_is_refused() {
    // Cut inside the image data's sub-block, just after a 0x3b byte of the data.
    let mut cut = b"GIF89a\x01\x00\x01\x00\x00\x00\x00".to_vec();
    cut.extend_from_slice(b"\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x05ab;");
    assert_eq!(check_whole(&cut).map(|_| ()), Err(ImageError::Malformed));
    let (_, gif) = OFFERED[0];
    for at in 13..gif.len() - 1 {
        assert_eq!(
            check_whole(&gif[..at]).map(|_| ()),
            Err(ImageError::Malformed),
            "the GIF cut at {at}"
        );
    }
}

#[test]
fn a_box_of_size_zero_is_only_a_last_mdat() {
    let mut heif = boxes(&[(b"ftyp", 24)]);
    heif.extend_from_slice(b"\x00\x00\x00\x00meta");
    heif.extend_from_slice(&[0; 32]);
    assert_eq!(check_whole(&heif).map(|_| ()), Err(ImageError::Malformed));
    heif[28..32].copy_from_slice(b"mdat");
    assert_eq!(check_whole(&heif).map(|_| ()), Ok(()));
}

#[test]
fn a_large_size_below_its_header_is_refused() {
    // A 64-bit size of 12, though the box's header alone is 16 bytes; the 12 bytes after it
    // would read as a box of their own.
    let mut heif = boxes(&[(b"ftyp", 24)]);
    heif.extend_from_slice(b"\x00\x00\x00\x01mdat");
    heif.extend_from_slice(&12u64.to_be_bytes());
    heif.extend_from_slice(&[0; 8]);
    assert_eq!(check_whole(&heif).map(|_| ()), Err(ImageError::Malformed));
}

#[test]
fn a_riff_size_below_its_form_is_refused() {
    for claimed in 0..4 {
        assert_eq!(
            check_whole(&riff(b"WEBP", claimed, 12)).map(|_| ()),
            Err(ImageError::Malformed),
            "a RIFF size of {claimed}"
        );
    }
    assert_eq!(check_whole(&riff(b"WEBP", 4, 12)).map(|_| ()), Ok(()));
}

#[test]
fn a_rotated_jpeg_decodes_upright() {
    let header = AppleDecoder
        .header(ROTATED_JPEG, &CancelToken::new())
        .expect("reads");
    assert_eq!((header.width_px(), header.height_px()), (8, 16));
    let image = decode(ROTATED_JPEG, big_ask()).expect("decodes");
    assert_eq!((image.width_px(), image.height_px()), (8, 16));
    let at = |x: usize, y: usize| {
        let i = (y * 8 + x) * 4;
        (image.pixels()[i], image.pixels()[i + 2])
    };
    // A quarter turn clockwise puts the stored left column on top.
    let (red, blue) = at(4, 3);
    assert!(red > 200 && blue < 60, "the top half is red: {red}, {blue}");
    let (red, blue) = at(4, 12);
    assert!(
        red < 60 && blue > 200,
        "the bottom half is blue: {red}, {blue}"
    );
}

#[test]
fn an_ask_scales_down_keeping_the_aspect() {
    let image = decode(ROTATED_JPEG, DecodeAsk::new(100, 8)).expect("decodes");
    assert_eq!((image.width_px(), image.height_px()), (4, 8));
    let image = decode(&four_pixels(), DecodeAsk::new(1, 4_096)).expect("decodes");
    assert_eq!((image.width_px(), image.height_px()), (1, 1));
}

#[test]
fn every_cf_object_is_released() {
    probe::reset();
    decode(&four_pixels(), big_ask()).expect("decodes");
    decode(OPAQUE_JPEG, big_ask()).expect("decodes");
    let _ = decode(&OPAQUE_JPEG[..100], big_ask());
    // A GIF whose blocks reach the trailer, so it passes the walk, with no image in it.
    let _ = decode(b"GIF89a\x01\x00\x01\x00\x00\x00\x00;", big_ask());
    let _ = AppleDecoder.header(OPAQUE_JPEG, &CancelToken::new());
    assert!(probe::made() > 10, "objects were made: {}", probe::made());
    assert_eq!(probe::released(), probe::made());
}

#[test]
fn the_cf_data_retain_count_returns_to_one() {
    probe::reset();
    decode(&four_pixels(), big_ask()).expect("decodes");
    assert_eq!(probe::data_retains(), vec![1]);
    probe::reset();
    // A GIF whose blocks reach the trailer, so it passes the walk, with no image in it.
    let _ = decode(b"GIF89a\x01\x00\x01\x00\x00\x00\x00;", big_ask());
    let _ = AppleDecoder.header(ROTATED_JPEG, &CancelToken::new());
    assert_eq!(probe::data_retains(), vec![1, 1]);
}

#[test]
fn the_thumbnail_size_is_checked_before_allocating() {
    let ask = DecodeAsk::new(10, 10);
    assert_eq!(thumbnail_sides(10, 10, ask), Ok((10, 10)));
    assert_eq!(thumbnail_sides(11, 10, ask), Err(ImageError::TooManyPixels));
    assert_eq!(thumbnail_sides(10, 11, ask), Err(ImageError::TooManyPixels));
    assert_eq!(thumbnail_sides(0, 10, ask), Err(ImageError::Malformed));
    assert_eq!(
        thumbnail_sides(usize::MAX, 1, big_ask()),
        Err(ImageError::TooManyPixels)
    );
    assert_eq!(
        thumbnail_sides(4_096, 4_096, big_ask()),
        Err(ImageError::TooManyPixels),
        "64 MiB is past the decoded cap"
    );
}

#[test]
fn a_cancelled_token_is_refused() {
    let cancel = CancelToken::new();
    cancel.cancel();
    probe::reset();
    assert_eq!(
        AppleDecoder
            .decode(&four_pixels(), big_ask(), &cancel)
            .err(),
        Some(ImageError::Cancelled)
    );
    assert_eq!(probe::made(), probe::released());
}

#[test]
fn a_thousand_decodes_leave_the_footprint_flat() {
    let test = "image_decoder::tests::a_thousand_decodes_leave_the_footprint_flat";
    in_own_process(test, || {
        let encoded = png(64, 64, &[90; 64 * 64 * 4]);
        for _ in 0..50 {
            decode(&encoded, big_ask()).expect("decodes");
        }
        let before = footprint_bytes();
        for _ in 0..1_000 {
            decode(&encoded, big_ask()).expect("decodes");
        }
        let grown = footprint_bytes().saturating_sub(before);
        assert!(grown < 4 << 20, "the footprint grew by {grown} bytes");
    });
}

/// The process's physical footprint, `task_vm_info.phys_footprint` from `task_info`.
fn footprint_bytes() -> u64 {
    // `mach/task_info.h`: `TASK_VM_INFO` is 22; the structure is packed to 4 bytes, and
    // `phys_footprint` is its 19th field, at byte 144 (`virtual_size`, two `integer_t`, then
    // 64-bit fields).
    const TASK_VM_INFO: u32 = 22;
    const PHYS_FOOTPRINT_WORD: usize = 144 / 4;
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn task_info(task: u32, flavor: u32, info: *mut u32, count: *mut u32) -> i32;
    }
    let mut info = [0u32; 128];
    let mut count = info.len() as u32;
    // SAFETY: `info` holds `count` words, which `task_info` writes at most; `mach_task_self_`
    // is the task port the system sets at start, read once.
    let result = unsafe { task_info(mach_task_self_, TASK_VM_INFO, info.as_mut_ptr(), &mut count) };
    assert_eq!(result, 0, "task_info answers");
    assert!(
        count as usize > PHYS_FOOTPRINT_WORD + 1,
        "the field is filled"
    );
    u64::from(info[PHYS_FOOTPRINT_WORD]) | (u64::from(info[PHYS_FOOTPRINT_WORD + 1]) << 32)
}

/// Each declared name, at the header and line `bindings.rs` names, with its availability where
/// the header states one. Run on a Mac with Xcode-beta: `-- --ignored`.
#[test]
#[ignore = "reads the SDK of /Applications/Xcode-beta.app"]
fn declarations_match_the_sdk_headers() {
    const FRAMEWORKS: &str = "/Applications/Xcode-beta.app/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk/System/Library/Frameworks";
    const IMAGE_IO: &str = "IMAGEIO_AVAILABLE_STARTING(10.4, 4.0)";
    let table: &[(&str, usize, &str, &str)] = &[
        (
            "ImageIO/CGImageSource.h",
            295,
            "CGImageSourceCreateWithData",
            IMAGE_IO,
        ),
        (
            "ImageIO/CGImageSource.h",
            378,
            "CGImageSourceCopyPropertiesAtIndex",
            IMAGE_IO,
        ),
        (
            "ImageIO/CGImageSource.h",
            424,
            "CGImageSourceCreateThumbnailAtIndex",
            IMAGE_IO,
        ),
        (
            "ImageIO/CGImageSource.h",
            508,
            "CGImageSourceGetStatusAtIndex",
            IMAGE_IO,
        ),
        (
            "ImageIO/CGImageSource.h",
            329,
            "CGImageSourceGetType",
            IMAGE_IO,
        ),
        (
            "CoreFoundation/CFString.h",
            100,
            "typedef UInt32 CFStringEncoding",
            "",
        ),
        (
            "CoreFoundation/CFString.h",
            111,
            "kCFStringEncodingASCII = 0x0600",
            "",
        ),
        ("CoreFoundation/CFString.h", 294, "CFStringGetCString", ""),
        (
            "ImageIO/CGImageSource.h",
            129,
            "kCGImageSourceShouldCache",
            IMAGE_IO,
        ),
        (
            "ImageIO/CGImageSource.h",
            198,
            "kCGImageSourceCreateThumbnailFromImageAlways",
            IMAGE_IO,
        ),
        (
            "ImageIO/CGImageSource.h",
            210,
            "kCGImageSourceThumbnailMaxPixelSize",
            IMAGE_IO,
        ),
        (
            "ImageIO/CGImageSource.h",
            222,
            "kCGImageSourceCreateThumbnailWithTransform",
            IMAGE_IO,
        ),
        (
            "ImageIO/CGImageSource.h",
            59,
            "kCGImageStatusComplete = 0",
            "",
        ),
        (
            "ImageIO/CGImageSource.h",
            47,
            "kCGImageStatusUnknownType = -3",
            "",
        ),
        (
            "ImageIO/CGImageProperties.h",
            160,
            "kCGImagePropertyPixelHeight",
            IMAGE_IO,
        ),
        (
            "ImageIO/CGImageProperties.h",
            166,
            "kCGImagePropertyPixelWidth",
            IMAGE_IO,
        ),
        (
            "ImageIO/CGImageProperties.h",
            212,
            "kCGImagePropertyOrientation",
            IMAGE_IO,
        ),
        (
            "CoreGraphics/CGBitmapContext.h",
            77,
            "CGBitmapContextCreate",
            "",
        ),
        (
            "CoreGraphics/CGBitmapContext.h",
            80,
            "API_AVAILABLE(macos(10.0), ios(2.0))",
            "",
        ),
        ("CoreGraphics/CGContext.h", 683, "CGContextDrawImage", ""),
        (
            "CoreGraphics/CGContext.h",
            685,
            "API_AVAILABLE(macos(10.0), ios(2.0))",
            "",
        ),
        ("CoreGraphics/CGContext.h", 899, "CGContextRelease", ""),
        (
            "CoreGraphics/CGColorSpace.h",
            335,
            "CGColorSpaceCreateWithName",
            "",
        ),
        ("CoreGraphics/CGColorSpace.h", 93, "kCGColorSpaceSRGB", ""),
        (
            "CoreGraphics/CGColorSpace.h",
            347,
            "CGColorSpaceRelease",
            "",
        ),
        ("CoreGraphics/CGImage.h", 23, "kCGImageAlphaNone,", ""),
        (
            "CoreGraphics/CGImage.h",
            24,
            "kCGImageAlphaPremultipliedLast,",
            "",
        ),
        (
            "CoreGraphics/CGImage.h",
            28,
            "kCGImageAlphaNoneSkipLast,",
            "",
        ),
        (
            "CoreGraphics/CGImage.h",
            29,
            "kCGImageAlphaNoneSkipFirst,",
            "",
        ),
        (
            "CoreGraphics/CGImage.h",
            46,
            "kCGImageByteOrder32Big    = (4 << 12)",
            "",
        ),
        ("CoreGraphics/CGImage.h", 313, "CGImageRelease", ""),
        ("CoreGraphics/CGImage.h", 323, "CGImageGetWidth", ""),
        ("CoreGraphics/CGImage.h", 328, "CGImageGetHeight", ""),
        ("CoreGraphics/CGImage.h", 354, "CGImageGetAlphaInfo", ""),
        ("CoreGraphics/CGGeometry.h", 47, "struct CGRect", ""),
        (
            "CoreFoundation/CFCGTypes.h",
            45,
            "typedef CGFLOAT_TYPE CGFloat",
            "",
        ),
        (
            "CoreFoundation/CFData.h",
            28,
            "CFDataCreateWithBytesNoCopy",
            "",
        ),
        ("CoreFoundation/CFBase.h", 666, "kCFAllocatorNull", ""),
        ("CoreFoundation/CFBase.h", 772, "CFGetTypeID", ""),
        ("CoreFoundation/CFBase.h", 781, "CFRelease", ""),
        ("CoreFoundation/CFBase.h", 787, "CFGetRetainCount", ""),
        (
            "CoreFoundation/CFDictionary.h",
            118,
            "kCFTypeDictionaryKeyCallBacks",
            "",
        ),
        (
            "CoreFoundation/CFDictionary.h",
            169,
            "kCFTypeDictionaryValueCallBacks",
            "",
        ),
        (
            "CoreFoundation/CFDictionary.h",
            284,
            "CFDictionaryCreate",
            "",
        ),
        (
            "CoreFoundation/CFDictionary.h",
            514,
            "CFDictionaryGetValue",
            "",
        ),
        ("CoreFoundation/CFNumber.h", 21, "kCFBooleanTrue", ""),
        ("CoreFoundation/CFNumber.h", 23, "kCFBooleanFalse", ""),
        (
            "CoreFoundation/CFNumber.h",
            36,
            "kCFNumberSInt64Type = 4",
            "",
        ),
        ("CoreFoundation/CFNumber.h", 64, "CFNumberGetTypeID", ""),
        ("CoreFoundation/CFNumber.h", 74, "CFNumberCreate", ""),
        ("CoreFoundation/CFNumber.h", 105, "CFNumberGetValue", ""),
        ("CoreFoundation/CFBundle.h", 53, "CFBundleGetMainBundle", ""),
        (
            "CoreFoundation/CFBundle.h",
            118,
            "CFBundleCopyResourcesDirectoryURL",
            "",
        ),
        (
            "CoreFoundation/CFURL.h",
            118,
            "CFURLGetFileSystemRepresentation",
            "",
        ),
    ];
    for &(header, line, name, availability) in table {
        let (framework, file) = header.split_once('/').expect("framework/file");
        let path = format!("{FRAMEWORKS}/{framework}.framework/Headers/{file}");
        let text = std::fs::read_to_string(&path).expect("the header reads");
        let found = text.lines().nth(line - 1).unwrap_or("");
        assert!(
            found.contains(name),
            "{header}:{line} lacks {name}: {found}"
        );
        assert!(
            found.contains(availability),
            "{header}:{line} lacks {availability}: {found}"
        );
    }
}
