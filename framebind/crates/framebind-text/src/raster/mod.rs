//! Rasterising one glyph: the dispatch over a font's color format and the sources it tries.
//! Outlines are drawn by [`outline`] (read-fonts' outlines, filled by [`fill`]), `COLR` paint
//! graphs and version 0 layers by [`crate::colr`] (read-fonts' paint walk into the framework's
//! painter), and the color bitmaps of `CBDT` and `sbix` strikes by [`strike`] (the framework's own PNG
//! decoder, [`png`]).

mod embolden;
pub(crate) mod fill;
pub(crate) mod outline;
pub(crate) mod png;
mod resample;
pub(crate) mod strike;
pub(crate) mod wiped;
pub(crate) mod work;

use crate::atlas::Bitmap;
use crate::colr::{self, ColrGlyph};
use crate::font::{ColorFormat, Font};
use crate::layout::{MAX_COLOR_ATLAS_PX, SUBPIXEL_BUCKETS};
use crate::weight;
use outline::{Drawn, OutlineScratch, OutlineSettings};
use strike::StrikeGlyph;
use work::Work;

/// A rasterised glyph and the atlas it belongs in.
pub(crate) enum Raster {
    /// Coverage, one byte per pixel.
    Grey(Bitmap),
    /// Straight sRGB RGBA, four bytes per pixel.
    Color(Bitmap),
    /// A `COLR` glyph too big for any color atlas, left undrawn.
    TooBig,
    /// An outline whose control box does not fit the grey atlas, left undrawn.
    OutlineTooBig,
    /// A color glyph that could not be painted and has no outline to draw instead.
    Missing,
    /// An outline that costs more than one glyph may, left undrawn ([`work`]): the glyph is
    /// blank at every sub-pixel position.
    Refused,
}

/// What the painter keeps for rasterising: the outline path's lists and working memory, which
/// the `COLR` painter also draws its outlines with. A strike's buffers are made for each glyph
/// and wiped when it is drawn.
#[derive(Default)]
pub(crate) struct RasterScratch {
    pub(crate) outlines: OutlineScratch,
}

/// One glyph to rasterise: its id, its size in px, its sub-pixel bucket, the weight it is drawn
/// at, its font's color format and the grey atlas's largest side.
#[derive(Clone, Copy)]
pub(crate) struct RasterRequest {
    pub glyph: u16,
    pub px: f32,
    pub bucket: u8,
    pub weight: u16,
    pub format: ColorFormat,
    pub max_grey_px: u32,
}

/// Rasterises one glyph, unhinted, offset by the sub-pixel bucket, at the request's weight and
/// emboldened as far as `look` says ([`weight::raster`]). Strike fonts try their color bitmap,
/// then their `COLR` records, then the outline; `Layers` fonts their `COLR` records, then the
/// outline; COLRv1 fonts their paint graph, then the outline (see [`crate::colr`], which paints
/// a glyph from version 1 where it has a graph, else version 0); other fonts the outline alone,
/// as coverage. A glyph with nothing to draw gives an empty grey
/// bitmap so the atlas remembers it ([`Raster::Missing`] when its color failed too). `None`
/// when the font is retired, or retires while its glyph is read.
///
/// What it cost is counted in `scratch` ([`OutlineScratch::take_spent`]), but for a source whose
/// read panicked.
pub(crate) fn rasterise(
    font: &Font,
    scratch: &mut RasterScratch,
    request: &RasterRequest,
    look: &weight::Raster,
) -> Option<Raster> {
    let RasterRequest {
        glyph, px, format, ..
    } = *request;
    // A color glyph this large cannot fit in the color atlas, and scaling a bitmap to it
    // would allocate 4 bytes per pixel of it first.
    if format.has_color() && px >= MAX_COLOR_ATLAS_PX as f32 {
        return Some(Raster::Grey(blank_bitmap()));
    }
    let color_failed = match color_raster(font, scratch, request)? {
        ColorOutcome::Done(raster) => return Some(raster),
        ColorOutcome::Failed => true,
        ColorOutcome::NotColor => format == ColorFormat::UnreadableColr,
    };
    let missing = || {
        if color_failed {
            Raster::Missing
        } else {
            Raster::Grey(blank_bitmap())
        }
    };
    let settings = OutlineSettings {
        px,
        offset_px: f32::from(request.bucket) / f32::from(SUBPIXEL_BUCKETS),
        embolden_px: look.embolden,
        max_side_px: request.max_grey_px,
    };
    let outlines = &mut scratch.outlines;
    let drawn = font.call_at(request.weight, |model| {
        outline::draw(model, glyph, settings, outlines)
    })?;
    Some(match drawn {
        Drawn::Coverage(bmp) => Raster::Grey(bmp),
        Drawn::Refused if !color_failed => Raster::Refused,
        Drawn::Blank | Drawn::NoOutline | Drawn::Refused => missing(),
        Drawn::TooBig => Raster::OutlineTooBig,
    })
}

/// What a glyph's color sources gave.
enum ColorOutcome {
    /// The glyph's raster: it is done.
    Done(Raster),
    /// It should have been in color and was not: its outline is all that is left.
    Failed,
    /// No color source has it: its outline is next.
    NotColor,
}

/// `request`'s glyph from its font's color sources, in order: a strike font's bitmap
/// ([`strike`]), then its `COLR` records; a `Layers` font's `COLR` records; a COLRv1 font's
/// paint graph. A strike font whose bitmap cannot be read and has no `COLR` record has failed:
/// its outline is next, else it is missing. `None` when the font is retired.
fn color_raster(
    font: &Font,
    scratch: &mut RasterScratch,
    request: &RasterRequest,
) -> Option<ColorOutcome> {
    let RasterRequest { glyph, px, .. } = *request;
    let (records, strike_failed) = match request.format {
        ColorFormat::Bitmap => {
            let apple = font.is_apple_color_emoji();
            let work = Work::unbounded();
            let drawn = font.call(|model| strike::draw(model, glyph, px, apple, &work));
            scratch.outlines.note_spent(work.spent());
            match drawn? {
                StrikeGlyph::Drawn(bmp) => return Some(ColorOutcome::Done(Raster::Color(bmp))),
                StrikeGlyph::Empty => {
                    return Some(ColorOutcome::Done(Raster::Grey(blank_bitmap())));
                }
                StrikeGlyph::TooBig => return Some(ColorOutcome::Done(Raster::TooBig)),
                StrikeGlyph::NoBitmap => (colr::Records::Layers, false),
                StrikeGlyph::Failed => (colr::Records::Layers, true),
            }
        }
        ColorFormat::Layers => (colr::Records::Layers, false),
        ColorFormat::ColrV1 => (colr::Records::Graph, false),
        ColorFormat::Mono | ColorFormat::UnreadableColr => return Some(ColorOutcome::NotColor),
    };
    let outlines = &mut scratch.outlines;
    let drawn = font.call_at(request.weight, |model| {
        colr::draw(model, glyph, px, outlines, records)
    })?;
    Some(match drawn {
        ColrGlyph::Drawn {
            w,
            h,
            left,
            top,
            mut rgba,
        } => {
            // The raster is premultiplied; the color atlas holds straight RGBA.
            unpremultiply(&mut rgba);
            ColorOutcome::Done(Raster::Color(Bitmap {
                w,
                h,
                left,
                top,
                data: rgba,
            }))
        }
        ColrGlyph::TooBig => ColorOutcome::Done(Raster::TooBig),
        ColrGlyph::Blank => ColorOutcome::Done(Raster::Grey(blank_bitmap())),
        ColrGlyph::Failed => ColorOutcome::Failed,
        ColrGlyph::NotColor if strike_failed => ColorOutcome::Failed,
        ColrGlyph::NotColor => ColorOutcome::NotColor,
    })
}

/// Nothing to draw: the atlas remembers the glyph as blank.
pub(crate) fn blank_bitmap() -> Bitmap {
    Bitmap {
        w: 0,
        h: 0,
        left: 0,
        top: 0,
        data: Vec::new(),
    }
}

/// Premultiplied RGBA to straight RGBA, in place.
fn unpremultiply(rgba: &mut [u8]) {
    /// The alphas of four opaque pixels.
    const OPAQUE: [u8; 16] = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
    let (fours, rest) = rgba.as_chunks_mut::<16>();
    for four in fours {
        let (pixels, opaque) = (u128::from_ne_bytes(*four), u128::from_ne_bytes(OPAQUE));
        // Most of an emoji is opaque or empty, and stays as it is.
        if pixels != 0 && pixels & opaque != opaque {
            *four = straight(*four);
        }
    }
    let mut last = [0; 16];
    last[..rest.len()].copy_from_slice(rest);
    rest.copy_from_slice(&straight(last)[..rest.len()]);
}

/// Four premultiplied pixels as straight ones: `(c * 255 + a / 2) / a` in whole numbers for each
/// color `c` under the alpha `a`, at most 255, and 0 where nothing is painted. The division is a
/// float's, sixteen side by side: a quotient is a multiple of `1 / a`, which no rounding of it takes
/// to the next whole number.
#[inline]
fn straight(px: [u8; 16]) -> [u8; 16] {
    let alphas: [u8; 16] = std::array::from_fn(|i| px[i | 3]);
    let mut out = [0; 16];
    for ((out, c), a) in out.iter_mut().zip(px).zip(alphas) {
        let scaled = u32::from(c) * 255 + u32::from(a / 2);
        let straight = (scaled as f32 / f32::from(a)) as u8;
        *out = if a == 0 { 0 } else { straight };
    }
    for i in [3, 7, 11, 15] {
        out[i] = px[i];
    }
    out
}

#[cfg(test)]
pub(crate) mod tests;
