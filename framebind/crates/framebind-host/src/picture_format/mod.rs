//! Checks that encoded bytes are a whole file of a supported picture format.
//!
//! A decoder would show a truncated file as a picture cut short. So every length in the container
//! must fit within the file, and the file must reach its end marker. A HEIF whose last box is an
//! `mdat` of size 0 has no known end and always passes.
//!
//! This finds files cut short in transfer, not crafted ones: a PNG with its data cut and its length
//! and CRC fixed still reaches the decoder.

use framebind_core::image::ImageError;

#[cfg(test)]
mod tests;

/// A supported format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// PNG.
    Png,
    /// JPEG.
    Jpeg,
    /// GIF.
    Gif,
    /// WebP.
    WebP,
    /// HEIF, HEIC or AVIF: an ISO base media file whose first box is `ftyp`.
    Boxes,
    /// BMP.
    Bmp,
}

/// The format of `bytes`.
///
/// # Errors
///
/// [`ImageError::Unsupported`] for any other format, [`ImageError::Malformed`] if the file is cut
/// short.
pub fn check_whole(bytes: &[u8]) -> Result<Format, ImageError> {
    let (format, whole) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        (Format::Png, png_is_whole(bytes))
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        (Format::Jpeg, jpeg_is_whole(bytes))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        (Format::Gif, gif_is_whole(bytes).is_some())
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12).is_none_or(|form| form == b"WEBP") {
        // A RIFF file cut inside its header counts as a cut WebP. The size includes the form's 4
        // bytes.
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

/// Every chunk (length, type, data, CRC) fits, and one of them is `IEND`.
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

/// The segments before the first scan fit, and the scans reach the end of image. Some cameras
/// append data after it.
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
            // A stuffed zero or a restart marker inside a scan.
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

/// The blocks reach the trailer `0x3b`. Bytes after it are ignored.
fn gif_is_whole(bytes: &[u8]) -> Option<()> {
    // The signature (6 bytes) and the logical screen descriptor (7), with its flags at 10.
    let mut at = 13 + color_table_len(*bytes.get(10)?);
    loop {
        match *bytes.get(at)? {
            0x3b => return Some(()),
            // An extension: its label, then sub-blocks.
            0x21 => at = after_sub_blocks(bytes, at + 2)?,
            // An image: its descriptor (flags last), its colour table, the LZW code size, then
            // sub-blocks.
            0x2c => {
                let flags = *bytes.get(at + 9)?;
                at = after_sub_blocks(bytes, at + 10 + color_table_len(flags) + 1)?;
            }
            _ => return None,
        }
    }
}

/// None, or 3 × 2^(n + 1) bytes.
fn color_table_len(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 0x07) + 1)
    }
}

/// The position after the sub-blocks at `at` and their empty block. `None` if one passes the end.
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

/// The top-level boxes end exactly at the file's end, or the last one is an `mdat` of size 0. A
/// 64-bit size includes its 16-byte header.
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
