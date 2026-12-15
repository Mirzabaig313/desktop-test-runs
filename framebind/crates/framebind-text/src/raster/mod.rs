//! Rasterising one glyph: the dispatch over a font's color format and the sources it tries.
//! Outlines are drawn by [`outline`] (read-fonts' outlines into zeno); color bitmaps and
//! `COLR` version 0 layers are still drawn by swash.

mod embolden;
pub(crate) mod outline;

use swash::scale::image::{Content, Image};
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Format, Vector};

use crate::atlas::Bitmap;
use crate::colr::{self, ColrGlyph};
use crate::font::{ColorFormat, Font};
use crate::layout::{MAX_COLOR_ATLAS_PX, SUBPIXEL_BUCKETS};
use crate::weight;
use outline::{Drawn, OutlineScratch, OutlineSettings};

/// The opaque black that `COLR` layers with palette index 0xFFFF ("the text color") are
/// painted in. Color glyphs are never tinted with the text color (only its alpha applies), so
/// a fixed foreground keeps them the same in every text color; black is what the layers of
/// emoji fonts expect for their outlines.
const COLR_FOREGROUND: [u8; 4] = [0, 0, 0, 255];

/// Color fonts: bitmaps (CBDT, sbix) first, then COLR version 0 layers, both drawn by swash;
/// then the outline, drawn by [`outline`].
const COLOR_SOURCES: [Source; 2] = [
    Source::ColorBitmap(StrikeWith::BestFit),
    Source::ColorOutline(0),
];

/// A rasterised glyph and the atlas it belongs in.
pub(crate) enum Raster {
    /// Coverage, one byte per pixel.
    Grey(Bitmap),
    /// Straight sRGB RGBA, four bytes per pixel.
    Color(Bitmap),
    /// A COLRv1 glyph too big for any color atlas, left undrawn.
    TooBig,
    /// An outline whose control box does not fit the grey atlas, left undrawn.
    OutlineTooBig,
    /// A color glyph that could not be painted and has no outline to draw instead.
    Missing,
}

/// What the painter keeps for rasterising: swash's context, for color bitmaps and `COLR`
/// version 0 layers, and the outline path's lists and working memory.
#[derive(Default)]
pub(crate) struct RasterScratch {
    pub(crate) swash: ScaleContext,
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
/// emboldened as far as `look` says ([`weight::raster`]). Fonts with color glyphs try their
/// color bitmap, then their `COLR` v0 layers, then the outline; COLRv1 fonts their paint graph
/// (see [`crate::colr`]), then the outline; other fonts the outline alone, as coverage. A glyph
/// with nothing to draw gives an empty grey bitmap so the atlas remembers it
/// ([`Raster::Missing`] when its color failed too). `None` when the font is retired, or retires
/// while its glyph is read.
pub(crate) fn rasterise(
    font: &Font,
    scratch: &mut RasterScratch,
    request: &RasterRequest,
    look: &weight::Raster,
) -> Option<Raster> {
    let RasterRequest {
        glyph, px, format, ..
    } = *request;
    let blank = || Raster::Grey(blank_bitmap());
    // A color glyph this large cannot fit in the color atlas, and scaling a bitmap to it
    // would allocate 4 bytes per pixel of it first.
    if format.has_color() && px >= MAX_COLOR_ATLAS_PX as f32 {
        return Some(blank());
    }
    // The glyph should have been in color and was not: its outline is all that is left.
    let mut color_failed = format == ColorFormat::UnreadableColr;
    if format == ColorFormat::ColrV1 {
        let face = font.ttf_face()?;
        match colr::draw(&face, ttf_parser::GlyphId(glyph), px) {
            ColrGlyph::Drawn {
                w,
                h,
                left,
                top,
                mut rgba,
            } => {
                // The raster is premultiplied; the color atlas holds straight RGBA.
                unpremultiply(&mut rgba);
                return Some(Raster::Color(Bitmap {
                    w,
                    h,
                    left,
                    top,
                    data: rgba,
                }));
            }
            ColrGlyph::TooBig => return Some(Raster::TooBig),
            ColrGlyph::Failed => color_failed = true,
            ColrGlyph::NotColor => {}
        }
    }
    let missing = || {
        if color_failed {
            Raster::Missing
        } else {
            blank()
        }
    };
    if matches!(format, ColorFormat::Bitmap | ColorFormat::Layers) {
        match swash_color(font, &mut scratch.swash, request, look)? {
            SwashColor::Drawn(raster) => return Some(raster),
            SwashColor::Empty => return Some(missing()),
            SwashColor::NoSource => {}
        }
    }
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

/// What swash drew of a color font's glyph from its color sources.
enum SwashColor {
    /// The glyph from its color bitmap or its `COLR` v0 layers.
    Drawn(Raster),
    /// A source had the glyph and drew no pixel.
    Empty,
    /// Neither source has the glyph: its outline is next.
    NoSource,
}

/// A color font's glyph drawn by swash from its color bitmap or its `COLR` v0 layers. `None`
/// when the font is retired: its bytes are not read again.
fn swash_color(
    font: &Font,
    ctx: &mut ScaleContext,
    request: &RasterRequest,
    look: &weight::Raster,
) -> Option<SwashColor> {
    let font_ref = font.font_ref()?;
    // Always set the coordinates, empty ones too: the context keeps the last scaler's
    // otherwise, and would draw this glyph at another glyph's weight.
    let mut scaler = ctx
        .builder(font_ref)
        .size(request.px)
        .hint(false)
        .normalized_coords(&look.coords)
        .build();
    let offset = Vector::new(f32::from(request.bucket) / f32::from(SUBPIXEL_BUCKETS), 0.0);
    #[cfg(test)]
    SWASH_RENDERS.with(|n| n.set(n.get() + 1));
    let Some(image) = Render::new(&COLOR_SOURCES)
        .format(Format::Alpha)
        .offset(offset)
        .embolden(look.embolden)
        .default_color(COLR_FOREGROUND)
        .render(&mut scaler, request.glyph)
    else {
        return Some(SwashColor::NoSource);
    };
    let (w, h) = (image.placement.width, image.placement.height);
    if w == 0 || h == 0 {
        return Some(SwashColor::Empty);
    }
    Some(match image.content {
        Content::Color => {
            // COLR layers come out premultiplied (swash blends them in place); bitmaps are
            // straight, as PNG stores them. The color atlas holds straight RGBA.
            let layered = matches!(image.source, Source::ColorOutline(_));
            let mut bmp = bitmap(image);
            if layered {
                unpremultiply(&mut bmp.data);
            }
            SwashColor::Drawn(Raster::Color(bmp))
        }
        Content::Mask | Content::SubpixelMask => {
            // Neither color source makes coverage; were one to, its bytes go wiped as every
            // glyph's do, and the glyph is drawn blank.
            let mut data = image.data;
            crate::atlas::wipe(&mut data);
            SwashColor::Drawn(Raster::Grey(blank_bitmap()))
        }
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
    /// How many glyphs swash rendered on this thread through the painter's paths.
    static SWASH_RENDERS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The glyphs swash rendered on this thread through the painter's paths (not
/// [`swash_grey`]).
#[cfg(test)]
pub(crate) fn swash_renders() -> u64 {
    SWASH_RENDERS.with(std::cell::Cell::get)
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

#[cfg(test)]
mod tests;
