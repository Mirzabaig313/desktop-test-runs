//! A glyph's colour bitmap from a `CBDT` or `sbix` strike. The strike is chosen, placed and scaled
//! by swash's rules. Mask bitmaps and `EBDT` are not drawn.

use read_fonts::TableProvider;
use read_fonts::model;
use read_fonts::model::glyph::GlyphSourceOrder;
use read_fonts::model::glyph::bitmap::{BitmapGlyph, BitmapSource, Pixels};
use read_fonts::types::GlyphId;

use super::png::{self, Checksums, MAX_STRIKE_DECODE_BYTES, MAX_STRIKE_SIDE_PX};
use super::resample;
use super::wiped::WipedBytes;
use super::work::Work;
use crate::atlas::Bitmap;
use crate::colr::MAX_SIDE;
use crate::font::Detached;

/// Most strikes and index subtables of a font together, since read-fonts searches them all for each
/// glyph. Apple Color Emoji has 9 strikes, Noto Color Emoji 1 with 3 index subtables.
pub(crate) const MAX_STRIKE_TABLES: usize = 2_048;

/// Cost of each of those tables per glyph, in units of [`super::work`].
const STRIKE_TABLE_WORK: u64 = 10;

/// Cost of turning a byte of an uncompressed bitmap into straight RGBA.
const BGRA_BYTE_WORK: u64 = 1;

pub(crate) enum StrikeGlyph {
    /// Straight RGBA at the size drawn.
    Drawn(Bitmap),
    /// The glyph has no pixels, or none left at the size drawn.
    Empty,
    /// No strike holds a colour bitmap of the glyph.
    NoBitmap,
    /// The bitmap could not be read or is over a limit, or the font has more than
    /// [`MAX_STRIKE_TABLES`].
    Failed,
    /// A scaled side would be over [`MAX_SIDE`].
    TooBig,
}

impl Detached for StrikeGlyph {}

/// Draws `glyph` at `px` from the font's colour strikes. `apple` says whether the font is Apple
/// Color Emoji, which [`placement`] treats differently.
pub(crate) fn draw(
    font: &model::Font,
    glyph: u16,
    px: f32,
    apple: bool,
    work: &Work,
) -> StrikeGlyph {
    let strikes = font.bitmap_strikes_with(GlyphSourceOrder::COLOR_BITMAPS);
    let tables = strike_tables(font, strikes.len() as usize);
    if tables > MAX_STRIKE_TABLES {
        return StrikeGlyph::Failed;
    }
    work.spend(tables as u64 * STRIKE_TABLE_WORK);
    // swash truncates the size to whole pixels.
    let chosen = strikes.select_bitmap(GlyphId::new(u32::from(glyph)), Some(px.trunc().max(1.0)));
    let Some(bitmap) = chosen else {
        return StrikeGlyph::NoBitmap;
    };
    let (w, h) = (bitmap.width(), bitmap.height());
    // The vertical pixels per em of a `CBLC` strike, or the size of an `sbix` strike.
    let scale = px / f32::from(bitmap.ppem_y());
    at_scale(
        (w, h),
        scale,
        || match bitmap.pixels() {
            Pixels::Png(data) => png_pixels(data, (w, h), Checksums::Verify, work),
            Pixels::Bgra(bgra) => bgra_pixels(bgra.data(), (w, h), work),
            Pixels::Mask(_) => Decoded::NoBitmap,
        },
        || placement(font, &bitmap, bitmap.ppem_y(), apple),
        work,
    )
}

/// Counts the strikes and the index subtables that `CBLC` lists for them.
fn strike_tables(font: &model::Font, strikes: usize) -> usize {
    if strikes > MAX_STRIKE_TABLES {
        return strikes;
    }
    let sizes = font.tables().cblc();
    let sizes = sizes.as_ref().map_or(&[][..], |cblc| cblc.bitmap_sizes());
    sizes.iter().take(strikes).fold(strikes, |sum, size| {
        sum.saturating_add(size.number_of_index_subtables() as usize)
    })
}

pub(crate) enum Decoded {
    /// `w * h * 4` bytes.
    Rgba(WipedBytes),
    Failed,
    /// The bitmap is a mask, which is not drawn.
    NoBitmap,
}

/// Decodes the PNG `data`, which the strike says is `(w, h)` pixels.
pub(crate) fn png_pixels(
    data: &[u8],
    (w, h): (u32, u32),
    checksums: Checksums,
    work: &Work,
) -> Decoded {
    png::decode_with(data, w, h, checksums, work).map_or(Decoded::Failed, Decoded::Rgba)
}

/// Uncompressed 32-bit pixels as straight RGBA.
pub(crate) fn bgra_pixels(data: &[u8], (w, h): (u32, u32), work: &Work) -> Decoded {
    work.spend(data.len().min(MAX_STRIKE_DECODE_BYTES) as u64 * BGRA_BYTE_WORK);
    straight_rgba(data, w, h).map_or(Decoded::Failed, Decoded::Rgba)
}

/// Draws a strike bitmap of `(w, h)` pixels scaled by `scale`. The limits are checked before
/// `decode` reads a pixel. The fuzz target `strike_png` calls this too.
pub(crate) fn at_scale(
    (w, h): (u32, u32),
    scale: f32,
    decode: impl FnOnce() -> Decoded,
    place: impl FnOnce() -> (i32, i32),
    work: &Work,
) -> StrikeGlyph {
    if w == 0 || h == 0 {
        return StrikeGlyph::Empty;
    }
    if w > MAX_STRIKE_SIDE_PX || h > MAX_STRIKE_SIDE_PX {
        return StrikeGlyph::Failed;
    }
    // Checked before the decode, because a glyph that is too big is tried again and would be
    // decoded each time.
    let scaled = Scaled::of(w, h, scale);
    if scaled.too_big() {
        return StrikeGlyph::TooBig;
    }
    if scaled.empty() {
        return StrikeGlyph::Empty;
    }
    let rgba = match decode() {
        Decoded::Rgba(rgba) => rgba,
        Decoded::Failed => return StrikeGlyph::Failed,
        Decoded::NoBitmap => return StrikeGlyph::NoBitmap,
    };
    if scaled.is_scaled() {
        work.spend(resample::mitchell_work(w, h, scaled.w, scaled.h));
    }
    at_size(rgba, (w, h), place(), scaled)
}

/// A bitmap's size at the scale drawn. Each side is multiplied and truncated.
#[derive(Clone, Copy)]
struct Scaled {
    scale: f32,
    w: u32,
    h: u32,
}

impl Scaled {
    fn of(w: u32, h: u32, scale: f32) -> Self {
        Self {
            scale,
            w: (w as f32 * scale) as u32,
            h: (h as f32 * scale) as u32,
        }
    }

    fn is_scaled(self) -> bool {
        self.scale != 1.0
    }

    fn too_big(self) -> bool {
        self.is_scaled() && (self.w > MAX_SIDE || self.h > MAX_SIDE)
    }

    fn empty(self) -> bool {
        self.is_scaled() && (self.w == 0 || self.h == 0)
    }
}

/// Premultiplied BGRA to straight RGBA. `None` past [`MAX_STRIKE_DECODE_BYTES`], or when `data` is
/// not exactly `w * h * 4` bytes, which the scaling relies on.
pub(super) fn straight_rgba(data: &[u8], w: u32, h: u32) -> Option<WipedBytes> {
    let len = w as usize * h as usize * 4;
    if data.len() != len || len > MAX_STRIKE_DECODE_BYTES {
        return None;
    }
    let mut out = WipedBytes::with_capacity(len);
    for &[b, g, r, a] in data.as_chunks::<4>().0 {
        let straight = |c: u8| match a {
            0 => 0,
            255 => c,
            _ => ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
        };
        if !out.extend(&[straight(r), straight(g), straight(b), a]) {
            return None;
        }
    }
    Some(out)
}

/// The bitmap's left edge right of the pen and its top above the baseline, in strike pixels.
///
/// An `sbix` offset is to the glyph's bottom, so its height is added. Apple Color Emoji's glyphs
/// with a vertical offset of 0 are lowered by 100 font units.
fn placement(font: &model::Font, bitmap: &BitmapGlyph<'_>, ppem: u16, apple: bool) -> (i32, i32) {
    let left = bitmap.inner_x_bearing();
    let mut top = bitmap.inner_y_bearing();
    if bitmap.source() == BitmapSource::Sbix {
        if top == 0 && apple {
            let s = f32::from(ppem) / f32::from(font.units_per_em());
            top = (-100.0 * s).round() as i32;
        }
        top = top.saturating_add(bitmap.height() as i32);
    }
    (left, top)
}

/// Scales the bitmap and its placement. The caller has checked the size in `scaled`.
fn at_size(
    rgba: WipedBytes,
    size: (u32, u32),
    (left, top): (i32, i32),
    scaled: Scaled,
) -> StrikeGlyph {
    let (w, h) = size;
    if !scaled.is_scaled() {
        return StrikeGlyph::Drawn(Bitmap {
            w,
            h,
            left,
            top,
            data: rgba.into_vec(),
        });
    }
    let resampled = png::stage(png::Stage::Resample, || {
        resample::mitchell(&rgba, w, h, scaled.w, scaled.h)
    });
    StrikeGlyph::Drawn(Bitmap {
        w: scaled.w,
        h: scaled.h,
        left: (left as f32 * scaled.scale) as i32,
        top: (top as f32 * scaled.scale) as i32,
        data: resampled.into_vec(),
    })
}
