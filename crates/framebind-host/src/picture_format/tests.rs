//! The container walk over small files made here and over three of the Apple decoder's test
//! pictures (`framebind-apple/src/image_decoder/fixtures/`).

use framebind_core::image::ImageError;

use super::{Format, check_whole};

const OPAQUE_JPEG: &[u8] =
    include_bytes!("../../../framebind-apple/src/image_decoder/fixtures/opaque.jpg");
const ROTATED_JPEG: &[u8] =
    include_bytes!("../../../framebind-apple/src/image_decoder/fixtures/rotated.jpg");
const OPAQUE_GIF: &[u8] =
    include_bytes!("../../../framebind-apple/src/image_decoder/fixtures/opaque.gif");

/// A PNG of the chunks the walk reads: `IHDR`, `sRGB`, `IDAT` and `IEND`, each with its length
/// and a CRC of zeros, which the walk does not check.
fn four_pixels() -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, len) in [(b"IHDR", 13u32), (b"sRGB", 1), (b"IDAT", 29), (b"IEND", 0)] {
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(kind);
        out.resize(out.len() + len as usize + 4, 0);
    }
    out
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
    // TIFF, PDF and the other formats a system decoder reads are not offered to it.
    assert_eq!(
        check_whole(b"II*\x00\x08\x00\x00\x00rest"),
        Err(ImageError::Unsupported)
    );
}

#[test]
fn a_gif_cut_at_a_trailer_byte_is_refused() {
    // Cut inside the image data's sub-block, just after a 0x3b byte of the data.
    let mut cut = b"GIF89a\x01\x00\x01\x00\x00\x00\x00".to_vec();
    cut.extend_from_slice(b"\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x05ab;");
    assert_eq!(check_whole(&cut).map(|_| ()), Err(ImageError::Malformed));
    for at in 13..OPAQUE_GIF.len() - 1 {
        assert_eq!(
            check_whole(&OPAQUE_GIF[..at]).map(|_| ()),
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
