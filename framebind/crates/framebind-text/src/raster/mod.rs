//! Rasterises one glyph from the best source its font has: a colour bitmap ([`strike`]), a `COLR`
//! paint ([`crate::colr`]) or its outline ([`outline`]).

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

pub(crate) enum Raster {
    /// Coverage, one byte per pixel.
    Grey(Bitmap),
    /// Straight sRGB RGBA, four bytes per pixel.
    Color(Bitmap),
    /// A colour glyph too big for any colour atlas, left undrawn.
    TooBig,
    /// An outline that does not fit the grey atlas, left undrawn.
    OutlineTooBig,
    /// A colour glyph that could not be painted and has no outline.
    Missing,
    /// An outline that costs more than one glyph may ([`work`]). The glyph stays blank.
    Refused,
}

/// Buffers the painter keeps between glyphs. The `COLR` painter draws its outlines with them too.
#[derive(Default)]
pub(crate) struct RasterScratch {
    pub(crate) outlines: OutlineScratch,
}

#[derive(Clone, Copy)]
pub(crate) struct RasterRequest {
    pub glyph: u16,
    pub px: f32,
    pub bucket: u8,
    pub weight: u16,
    pub format: ColorFormat,
    pub max_grey_px: u32,
}

/// Rasterises one glyph, unhinted, from its colour sources and then its outline. A glyph with
/// nothing to draw gives an empty grey bitmap, so the atlas remembers it. `None` when the font is
/// retired.
///
/// The cost is added to `scratch` ([`OutlineScratch::take_spent`]), except for a source that
/// panicked.
pub(crate) fn rasterise(
    font: &Font,
    scratch: &mut RasterScratch,
    request: &RasterRequest,
    look: &weight::Raster,
) -> Option<Raster> {
    let RasterRequest {
        glyph, px, format, ..
    } = *request;
    // It cannot fit the colour atlas, and scaling a bitmap to it would allocate it first.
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

enum ColorOutcome {
    Done(Raster),
    /// It should have been in colour. Only its outline is left.
    Failed,
    NotColor,
}

/// Tries the font's colour sources in order. `None` when the font is retired.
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
            // The colour atlas holds straight RGBA.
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

/// The atlas remembers the glyph as blank.
pub(crate) fn blank_bitmap() -> Bitmap {
    Bitmap {
        w: 0,
        h: 0,
        left: 0,
        top: 0,
        data: Vec::new(),
    }
}

fn unpremultiply(rgba: &mut [u8]) {
    /// The alphas of four opaque pixels.
    const OPAQUE: [u8; 16] = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
    let (fours, rest) = rgba.as_chunks_mut::<16>();
    for four in fours {
        let (pixels, opaque) = (u128::from_ne_bytes(*four), u128::from_ne_bytes(OPAQUE));
        // Most of an emoji is opaque or empty and stays as it is.
        if pixels != 0 && pixels & opaque != opaque {
            *four = straight(*four);
        }
    }
    let mut last = [0; 16];
    last[..rest.len()].copy_from_slice(rest);
    rest.copy_from_slice(&straight(last)[..rest.len()]);
}

/// Four premultiplied pixels as straight ones: `(c * 255 + a / 2) / a` in whole numbers, at most
/// 255, and 0 for a clear pixel. The float division vectorises and is exact: a quotient is a
/// multiple of `1 / a`, which rounding never lifts to the next whole number.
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
