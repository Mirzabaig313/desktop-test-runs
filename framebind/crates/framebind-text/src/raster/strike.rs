//! A glyph's colour bitmap from a `CBDT` or `sbix` strike, drawn without swash but as swash drew
//! it: the strike read-fonts selects at the size truncated to whole pixels (swash's choice),
//! its PNG decoded by the framework's own decoder ([`super::png`]), placed by swash's rule and
//! scaled by swash's filter ([`super::resample`]). Only colour bitmaps are drawn: a strike's
//! mask bitmap is not, and `EBDT` is not read.

use read_fonts::model;
use read_fonts::model::glyph::GlyphSourceOrder;
use read_fonts::model::glyph::bitmap::{BitmapGlyph, BitmapSource, Pixels};
use read_fonts::types::GlyphId;

use super::png::{self, MAX_STRIKE_DECODE_BYTES, MAX_STRIKE_SIDE_PX};
use super::resample;
use super::wiped::WipedBytes;
use crate::atlas::Bitmap;
use crate::colr::MAX_SIDE;
use crate::font::Detached;

/// What a glyph's strikes gave.
pub(crate) enum StrikeGlyph {
    /// Its bitmap at the size drawn, straight RGBA.
    Drawn(Bitmap),
    /// The strike holds the glyph with no pixels, or with none left at the size drawn.
    Empty,
    /// No strike holds a colour bitmap of the glyph.
    NoBitmap,
    /// Its bitmap could not be read: a side over [`MAX_STRIKE_SIDE_PX`], or a PNG the decoder
    /// refuses.
    Failed,
    /// Scaled to the size drawn, a side would be over [`MAX_SIDE`], the most a colour glyph
    /// has.
    TooBig,
}

impl Detached for StrikeGlyph {}

/// `glyph` of `font` from its colour strikes at `px`; `apple` says whether the font is Apple
/// Color Emoji (`crate::font::Font::is_apple_color_emoji`), for swash's `sbix` placement.
pub(crate) fn draw(font: &model::Font, glyph: u16, px: f32, apple: bool) -> StrikeGlyph {
    let strikes = font.bitmap_strikes_with(GlyphSourceOrder::COLOR_BITMAPS);
    // swash chose the strike with the size truncated to whole pixels (`size as u16`).
    let chosen = strikes.select_bitmap(GlyphId::new(u32::from(glyph)), Some(px.trunc().max(1.0)));
    let Some(bitmap) = chosen else {
        return StrikeGlyph::NoBitmap;
    };
    let (w, h) = (bitmap.width(), bitmap.height());
    if w == 0 || h == 0 {
        return StrikeGlyph::Empty;
    }
    if w > MAX_STRIKE_SIDE_PX || h > MAX_STRIKE_SIDE_PX {
        return StrikeGlyph::Failed;
    }
    // swash's strike size: a `CBLC` strike's vertical pixels per em, an `sbix` strike's size.
    let scale = px / f32::from(bitmap.ppem_y());
    // Before the decode: a glyph too big is tried again later, and would be decoded each time.
    let scaled = Scaled::of(w, h, scale);
    if scaled.too_big() {
        return StrikeGlyph::TooBig;
    }
    if scaled.empty() {
        return StrikeGlyph::Empty;
    }
    let rgba = match bitmap.pixels() {
        Pixels::Png(data) => match png::decode(data, w, h) {
            Ok(rgba) => rgba,
            Err(_) => return StrikeGlyph::Failed,
        },
        Pixels::Bgra(bgra) => match straight_rgba(bgra.data(), w, h) {
            Some(rgba) => rgba,
            None => return StrikeGlyph::Failed,
        },
        Pixels::Mask(_) => return StrikeGlyph::NoBitmap,
    };
    let (left, top) = placement(font, &bitmap, bitmap.ppem_y(), apple);
    at_size(rgba, (w, h), (left, top), scaled)
}

/// A bitmap's size at the scale drawn, as swash scaled it: each side multiplied and truncated.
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

    /// Whether it is drawn at another size than its strike's.
    fn is_scaled(self) -> bool {
        self.scale != 1.0
    }

    /// Scaled, a side over [`MAX_SIDE`].
    fn too_big(self) -> bool {
        self.is_scaled() && (self.w > MAX_SIDE || self.h > MAX_SIDE)
    }

    /// Scaled to no pixel.
    fn empty(self) -> bool {
        self.is_scaled() && (self.w == 0 || self.h == 0)
    }
}

/// Uncompressed 32-bit colour of `w` by `h` pixels, premultiplied BGRA, as straight RGBA. `None`
/// past [`MAX_STRIKE_DECODE_BYTES`], or when `data` is not exactly `w * h * 4` bytes: the
/// scaling reads that many, and read-fonts' own cut to that length is not taken on trust.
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

/// The bitmap's left edge right of the pen and its top above the baseline, in pixels of its
/// strike, by swash's rule: a `CBDT` glyph's bearings; an `sbix` glyph's origin offset with its
/// height added (its offset is to the bottom), and Apple Color Emoji's glyphs, whose vertical
/// offset is 0, lowered by 100 font units at the strike's size. read-fonts' own placement (the
/// outline's side bearing and bottom, as CoreText places them) is not used: D-TEXT-11 keeps
/// swash's.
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

/// The bitmap `rgba` of `size` at the scale drawn, as swash scaled it: unchanged at its
/// strike's size, else its placement multiplied and truncated and its pixels resampled to
/// `scaled` (checked by the caller: no side over [`MAX_SIDE`], none 0).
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
