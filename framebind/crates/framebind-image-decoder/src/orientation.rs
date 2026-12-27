//! How a photo is turned: the one EXIF tag that says it, and the place of each stored pixel in the
//! upright picture.
//!
//! The block is hostile input. Only its first directory is read, once, and no offset to another
//! directory is followed, so a block whose offsets form a loop ends like any other.

/// The most bytes of an EXIF block that is read; a longer one is ignored and the picture is
/// upright.
pub(crate) const MAX_EXIF_BYTES: usize = 64 * 1024;

/// What some files put before the block itself.
const EXIF_PREFIX: &[u8] = b"Exif\0\0";
/// The number after the byte order in every TIFF header.
const TIFF_MARK: u16 = 42;
const ORIENTATION_TAG: u16 = 0x0112;
/// The TIFF type of a 16-bit number.
const TYPE_SHORT: u16 = 3;
/// A directory entry: tag, type, count, value.
const ENTRY_BYTES: usize = 12;

/// How the stored rows and columns become the upright picture: mirrored first, then turned over
/// the diagonal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Orientation {
    /// The stored columns run from right to left.
    mirrors_x: bool,
    /// The stored rows run from bottom to top.
    mirrors_y: bool,
    /// The stored rows are the upright picture's columns.
    swaps_sides: bool,
}

impl Orientation {
    /// The picture is stored as it is shown.
    pub(crate) const UPRIGHT: Self = Self {
        mirrors_x: false,
        mirrors_y: false,
        swaps_sides: false,
    };

    /// The orientation an EXIF block names, with or without the `Exif` prefix; upright when the
    /// block is longer than [`MAX_EXIF_BYTES`], cut, malformed, or has no usable tag.
    pub(crate) fn from_exif(block: &[u8]) -> Self {
        if block.len() > MAX_EXIF_BYTES {
            return Self::UPRIGHT;
        }
        let tiff = block.strip_prefix(EXIF_PREFIX).unwrap_or(block);
        orientation_value(tiff)
            .and_then(Self::from_value)
            .unwrap_or(Self::UPRIGHT)
    }

    /// The meaning of the tag's eight values: where the first stored row and the first stored
    /// column lie in the upright picture.
    fn from_value(value: u16) -> Option<Self> {
        let (mirrors_x, mirrors_y, swaps_sides) = match value {
            1 => (false, false, false), // top, left
            2 => (true, false, false),  // top, right
            3 => (true, true, false),   // bottom, right
            4 => (false, true, false),  // bottom, left
            5 => (false, false, true),  // left, top
            6 => (false, true, true),   // right, top
            7 => (true, true, true),    // right, bottom
            8 => (true, false, true),   // left, bottom
            _ => return None,
        };
        Some(Self {
            mirrors_x,
            mirrors_y,
            swaps_sides,
        })
    }

    /// The upright picture's sides for the stored ones, and the stored sides for the upright ones.
    pub(crate) fn turned_sides(self, (width, height): (u32, u32)) -> (u32, u32) {
        if self.swaps_sides {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Where the stored pixel in column `x` and row `y` lies in the upright picture. The pixel is
    /// inside the `stored` sides.
    pub(crate) fn upright_position(self, (x, y): (u32, u32), stored: (u32, u32)) -> (u32, u32) {
        debug_assert!(x < stored.0 && y < stored.1, "a pixel of the picture");
        let x = if self.mirrors_x { stored.0 - 1 - x } else { x };
        let y = if self.mirrors_y { stored.1 - 1 - y } else { y };
        if self.swaps_sides { (y, x) } else { (x, y) }
    }
}

/// The order of the bytes in the block's numbers.
#[derive(Clone, Copy)]
enum ByteOrder {
    Little,
    Big,
}

impl ByteOrder {
    fn u16_at(self, bytes: &[u8], offset: usize) -> Option<u16> {
        let two = *bytes.get(offset..)?.first_chunk()?;
        Some(match self {
            Self::Little => u16::from_le_bytes(two),
            Self::Big => u16::from_be_bytes(two),
        })
    }

    fn u32_at(self, bytes: &[u8], offset: usize) -> Option<u32> {
        let four = *bytes.get(offset..)?.first_chunk()?;
        Some(match self {
            Self::Little => u32::from_le_bytes(four),
            Self::Big => u32::from_be_bytes(four),
        })
    }
}

/// The orientation tag's number in the first directory of a TIFF block.
fn orientation_value(tiff: &[u8]) -> Option<u16> {
    let order = match tiff.get(..2)? {
        b"II" => ByteOrder::Little,
        b"MM" => ByteOrder::Big,
        _ => return None,
    };
    if order.u16_at(tiff, 2)? != TIFF_MARK {
        return None;
    }
    let directory = usize::try_from(order.u32_at(tiff, 4)?).ok()?;
    let count = usize::from(order.u16_at(tiff, directory)?);
    // The offset is inside the block, checked by the read above. A count that lies ends at the
    // block's own end.
    let entry = tiff[directory + 2..]
        .as_chunks::<ENTRY_BYTES>()
        .0
        .iter()
        .take(count)
        .find(|entry| order.u16_at(*entry, 0) == Some(ORIENTATION_TAG))?;
    let is_one_short = order.u16_at(entry, 2)? == TYPE_SHORT && order.u32_at(entry, 4)? == 1;
    if is_one_short {
        order.u16_at(entry, 8)
    } else {
        None
    }
}
