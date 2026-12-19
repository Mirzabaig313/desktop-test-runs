//! Rasterising one glyph: the dispatch over a font's color format and the sources it tries.
//! Outlines are drawn by [`outline`] (read-fonts' outlines into zeno), `COLR` paint graphs and
//! version 0 layers by [`crate::colr`] (read-fonts' paint walk into the framework's painter),
//! and the color bitmaps of `CBDT` and `sbix` strikes by [`strike`] (the framework's own PNG
//! decoder, [`png`]). No path here calls swash; the tests compare with it.

mod embolden;
pub(crate) mod outline;
pub(crate) mod png;
mod resample;
mod strike;
mod wiped;

#[cfg(test)]
use swash::scale::image::Image;
#[cfg(test)]
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
#[cfg(test)]
use swash::zeno::{Format, Vector};

use crate::atlas::Bitmap;
use crate::colr::{self, ColrGlyph};
use crate::font::{ColorFormat, Font};
use crate::layout::{MAX_COLOR_ATLAS_PX, SUBPIXEL_BUCKETS};
use crate::weight;
use outline::{Drawn, OutlineScratch, OutlineSettings};
use strike::StrikeGlyph;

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
/// then their `COLR` version 0 layers, then the outline; `Layers` fonts their layers, then the
/// outline; COLRv1 fonts their paint graph, then the outline (see [`crate::colr`]); other
/// fonts the outline alone, as coverage. A glyph with nothing to draw gives an empty grey
/// bitmap so the atlas remembers it ([`Raster::Missing`] when its color failed too). `None`
/// when the font is retired, or retires while its glyph is read.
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
        Drawn::Blank | Drawn::NoOutline => missing(),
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
/// ([`strike`]), then its `COLR` version 0 layers; a `Layers` font's layers; a COLRv1 font's
/// paint graph. A strike font whose bitmap cannot be read and has no layers has failed: its
/// outline is next, else it is missing. `None` when the font is retired.
fn color_raster(
    font: &Font,
    scratch: &mut RasterScratch,
    request: &RasterRequest,
) -> Option<ColorOutcome> {
    let RasterRequest { glyph, px, .. } = *request;
    let (records, strike_failed) = match request.format {
        ColorFormat::Bitmap => {
            let apple = font.is_apple_color_emoji();
            match font.call(|model| strike::draw(model, glyph, px, apple))? {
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

#[cfg(test)]
pub(crate) fn bitmap(image: Image) -> Bitmap {
    Bitmap {
        w: image.placement.width,
        h: image.placement.height,
        left: image.placement.left,
        top: image.placement.top,
        data: image.data,
    }
}

/// Premultiplied RGBA to straight RGBA, in place.
fn unpremultiply(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a == 0 {
            px[..3].fill(0);
        } else if a < 255 {
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many swash views of a font this thread made (`Font::font_ref`), the only way a
    /// rasterising path could reach swash.
    static SWASH_VIEWS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Counts a swash view of a font made on this thread.
#[cfg(test)]
pub(crate) fn note_swash_view() {
    SWASH_VIEWS.with(|n| n.set(n.get() + 1));
}

/// The swash views of a font this thread made: the references of the differential tests
/// ([`swash_grey`], [`swash_layers`], [`swash_strike`]) make one each, and no rasterising path
/// makes any (a font's load checks that swash reads it without counting).
#[cfg(test)]
pub(crate) fn swash_views() -> u64 {
    SWASH_VIEWS.with(std::cell::Cell::get)
}

/// `glyph` of `font` drawn by swash as the grey path drew it before the outline path (an
/// outline alone, unhinted, at `look`'s coordinates and synthetic bold, shifted by the
/// sub-pixel bucket): the reference of the differential tests, which leave with swash. `None`
/// when swash has no outline for it.
#[cfg(test)]
pub(crate) fn swash_grey(
    font: &Font,
    glyph: u16,
    px: f32,
    bucket: u8,
    look: &weight::Raster,
) -> Option<Bitmap> {
    let mut ctx = ScaleContext::new();
    let mut scaler = ctx
        .builder(font.font_ref()?)
        .size(px)
        .hint(false)
        .normalized_coords(&look.coords)
        .build();
    let offset = Vector::new(f32::from(bucket) / f32::from(SUBPIXEL_BUCKETS), 0.0);
    let image = Render::new(&[Source::Outline])
        .format(Format::Alpha)
        .offset(offset)
        .embolden(look.embolden)
        .render(&mut scaler, glyph)?;
    let bmp = bitmap(image);
    Some(if bmp.w == 0 || bmp.h == 0 {
        blank_bitmap()
    } else {
        bmp
    })
}

/// `glyph` of `font` drawn by swash from its `COLR` version 0 layers, as the color path drew
/// it before the layers went through [`crate::colr`] (palette 0, the foreground black, at
/// `look`'s coordinates, never emboldened), in straight RGBA: the reference of the version 0
/// differential, which leaves with swash. `None` when swash has no layers for it.
#[cfg(test)]
pub(crate) fn swash_layers(
    font: &Font,
    glyph: u16,
    px: f32,
    look: &weight::Raster,
) -> Option<Bitmap> {
    let mut ctx = ScaleContext::new();
    let mut scaler = ctx
        .builder(font.font_ref()?)
        .size(px)
        .hint(false)
        .normalized_coords(&look.coords)
        .build();
    let image = Render::new(&[Source::ColorOutline(0)])
        .format(Format::Alpha)
        .default_color([0, 0, 0, 255])
        .render(&mut scaler, glyph)?;
    let mut bmp = bitmap(image);
    if bmp.w == 0 || bmp.h == 0 {
        return Some(blank_bitmap());
    }
    unpremultiply(&mut bmp.data);
    Some(bmp)
}

/// `glyph` of `font` drawn by swash from its color bitmap at `px`, as the color path drew it
/// before the strikes went through [`strike`] (the strike chosen by swash's best fit, never
/// emboldened or offset), in straight RGBA: the reference of the strike differential, which
/// leaves with swash. `None` when swash has no bitmap for it.
#[cfg(test)]
pub(crate) fn swash_strike(font: &Font, glyph: u16, px: f32) -> Option<Bitmap> {
    let mut ctx = ScaleContext::new();
    let mut scaler = ctx.builder(font.font_ref()?).size(px).hint(false).build();
    let image = Render::new(&[Source::ColorBitmap(StrikeWith::BestFit)])
        .format(Format::Alpha)
        .render(&mut scaler, glyph)?;
    let bmp = bitmap(image);
    Some(if bmp.w == 0 || bmp.h == 0 {
        blank_bitmap()
    } else {
        bmp
    })
}

#[cfg(test)]
mod tests;
