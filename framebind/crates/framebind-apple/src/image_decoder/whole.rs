//! Whether encoded bytes hold a whole file of a format the decoder offers to ImageIO.
//!
//! ImageIO answers a truncated file's status as complete and decodes the part it has, so this
//! walks each format's container before ImageIO sees a byte: every length the file declares must
//! fit within it, and the file must reach its end marker. Only PNG, JPEG, GIF, WebP, the ISO base
//! media formats (HEIF, HEIC, AVIF) and BMP are offered; the other formats ImageIO reads (TIFF,
//! PDF, PSD and more) are refused as unsupported, which keeps their parsers away from outside
//! bytes. The walk names the format it matched, and the decoder then allows only the types
//! ImageIO may answer for it ([`Format::allows`]): an image sequence (`public.heics`,
//! `public.avis`) inside a box file is refused as unsupported too.
//!
//! The walk checks the container only. It refuses a file cut short in transfer, except a HEIF
//! whose last box is an `mdat` of size 0, which runs to the end of the file as given. It does not
//! refuse a crafted file whose chunks are each whole: a PNG whose image data was cut and its
//! length and CRC fixed, or a BMP cut and its size fixed, reaches ImageIO, which decodes what it
//! finds as it reads it.

use framebind_core::image::ImageError;

/// An offered format, as the walk matched it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Png,
    Jpeg,
    Gif,
    WebP,
    /// HEIF, HEIC or AVIF: an ISO base media file whose first box is `ftyp`.
    Boxes,
    Bmp,
}

impl Format {
    /// Whether `uti`, the type `CGImageSourceGetType` answers, is one the decoder offers for a
    /// file the walk matched as `self`.
    pub(crate) fn allows(self, uti: &[u8]) -> bool {
        let allowed: &[&[u8]] = match self {
            Format::Png => &[b"public.png"],
            Format::Jpeg => &[b"public.jpeg"],
            Format::Gif => &[b"com.compuserve.gif"],
            Format::WebP => &[b"org.webmproject.webp"],
            Format::Boxes => &[b"public.heic", b"public.heif", b"public.avif"],
            Format::Bmp => &[b"com.microsoft.bmp"],
        };
        allowed.contains(&uti)
    }
}

/// The format of `bytes`, when they are a whole file of an offered one.
///
/// # Errors
///
/// [`ImageError::Unsupported`] for a format that is not offered; [`ImageError::Malformed`] when
/// a length the file declares passes its end, or its end marker is missing.
pub(crate) fn check_whole(bytes: &[u8]) -> Result<Format, ImageError> {
    let (format, whole) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        (Format::Png, png_is_whole(bytes))
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        (Format::Jpeg, jpeg_is_whole(bytes))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        (Format::Gif, gif_is_whole(bytes).is_some())
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12).is_none_or(|form| form == b"WEBP") {
        // A RIFF file cut inside its header is a cut WebP; another RIFF form is not offered. The
        // size counts the form's 4 bytes, so it is at least 4.
        let fits = |size: u32| size >= 4 && u64::from(size) + 8 <= bytes.len() as u64;
        (
            Format::WebP,
            bytes.len() >= 12 && le_u32(bytes, 4).is_some_and(fits),
        )
    } else if bytes.get(4..8) == Some(b"ftyp") {
        (Format::Boxes, boxes_are_whole(bytes))
    } else if bytes.starts_with(b"BM") {
        let fits = |size: u32| size >= 14 && u64::from(size) <= bytes.len() as u64;
        (Format::Bmp, le_u32(bytes, 2).is_some_and(fits))
    } else {
        return Err(ImageError::Unsupported);
    };
    if whole {
        Ok(format)
    } else {
        Err(ImageError::Malformed)
    }
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Each chunk (length, type, data, CRC) fits, and one of them is `IEND`.
fn png_is_whole(bytes: &[u8]) -> bool {
    let mut at = 8usize;
    while let Some(length) = be_u32(bytes, at) {
        let end = at as u64 + 12 + u64::from(length);
        if end > bytes.len() as u64 {
            return false;
        }
        if bytes.get(at + 4..at + 8) == Some(b"IEND") {
            return true;
        }
        at = end as usize;
    }
    false
}

/// The markers before the first scan each fit, and the scans reach the end of image. Bytes after
/// the end of image (data some cameras append) are left alone.
fn jpeg_is_whole(bytes: &[u8]) -> bool {
    let mut at = 2usize;
    let mut in_scan = false;
    while at + 1 < bytes.len() {
        if bytes[at] != 0xff {
            if !in_scan {
                return false;
            }
            at += 1;
            continue;
        }
        match bytes[at + 1] {
            // A fill byte.
            0xff => at += 1,
            0xd9 => return in_scan,
            // A stuffed zero or a restart marker inside a scan; standalone markers.
            0x00 | 0xd0..=0xd7 if in_scan => at += 2,
            0x01 | 0xd0..=0xd7 => at += 2,
            0x00 => return false,
            marker => {
                let Some(length) = bytes.get(at + 2..at + 4) else {
                    return false;
                };
                let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
                if length < 2 {
                    return false;
                }
                at += 2 + length;
                if at > bytes.len() {
                    return false;
                }
                in_scan |= marker == 0xda;
            }
        }
    }
    false
}

/// The blocks after the header and screen descriptor (each extension's and image's sub-blocks
/// whole) reach the trailer, `0x3b`. Bytes after the trailer are left alone. `None` when a block
/// passes the end or an unknown block starts.
fn gif_is_whole(bytes: &[u8]) -> Option<()> {
    // The 6-byte signature, then the logical screen descriptor: 7 bytes, its flags at 10.
    let mut at = 13 + color_table_len(*bytes.get(10)?);
    loop {
        match *bytes.get(at)? {
            0x3b => return Some(()),
            // An extension: its label, then sub-blocks.
            0x21 => at = after_sub_blocks(bytes, at + 2)?,
            // An image: a 9-byte descriptor (flags last), its colour table, the LZW code size,
            // then sub-blocks.
            0x2c => {
                let flags = *bytes.get(at + 9)?;
                at = after_sub_blocks(bytes, at + 10 + color_table_len(flags) + 1)?;
            }
            _ => return None,
        }
    }
}

/// The bytes of the colour table a GIF flags byte declares: none, or 3 × 2^(n + 1).
fn color_table_len(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 0x07) + 1)
    }
}

/// Where the sub-blocks from `at` end, after their empty block; `None` when one passes the end.
/// Each step moves forward by at most 256 bytes and stops at the end, so `at` cannot overflow.
fn after_sub_blocks(bytes: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let size = usize::from(*bytes.get(at)?);
        at += 1 + size;
        if at > bytes.len() {
            return None;
        }
        if size == 0 {
            return Some(at);
        }
    }
}

/// The top-level boxes each fit and end exactly at the file's end, or a last `mdat` of size 0
/// runs to the end. A 64-bit size counts its 16-byte header, so it is at least 16.
fn boxes_are_whole(bytes: &[u8]) -> bool {
    let len = bytes.len() as u64;
    let mut at = 0u64;
    while at < len {
        let start = at as usize;
        let Some(size) = be_u32(bytes, start) else {
            return false;
        };
        let (size, least) = match size {
            0 => return bytes.get(start + 4..start + 8) == Some(b"mdat"),
            1 => match bytes.get(start + 8..start + 16) {
                Some(large) => (u64::from_be_bytes(large.try_into().unwrap_or_default()), 16),
                None => return false,
            },
            size => (u64::from(size), 8),
        };
        if size < least || at.saturating_add(size) > len {
            return false;
        }
        at += size;
    }
    true
}
