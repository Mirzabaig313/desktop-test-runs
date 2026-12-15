//! One COLRv1 glyph at a pixel size: its pixel box, then its paint graph drawn by
//! [`ColrRaster`] into a bitmap placed like any other glyph bitmap.
//!
//! Bounds: the glyph's `ClipList` box when the font has one (every Noto COLRv1 glyph does),
//! else a first, cheap pass over the paint graph that only unions the bounding boxes of the
//! outlines it refers to (each box's corners mapped through the transform current at that
//! point). Either is scaled to pixels, y-flipped, rounded outward and padded by 1 px, so
//! antialiased edges are never cut off.

use std::fmt;

use ttf_parser::colr::{ClipBox, CompositeMode, Paint, Painter};
use ttf_parser::{Face, GlyphId, RgbaColor, Transform};

use super::{Affine, ColrRaster, MAX_DEPTH, MAX_SIDE, PALETTE};

/// What palette index 0xFFFF ("the text color") paints with: opaque black, as for COLR
/// version 0 layers. Color glyphs are never tinted with the text color.
const FOREGROUND: RgbaColor = RgbaColor {
    red: 0,
    green: 0,
    blue: 0,
    alpha: 255,
};

/// The most paint visits times canvas pixels one glyph may cost (256 Mi): a 48 px emoji may
/// visit its whole budget of paints, a 600 px one about 700.
const MAX_PAINT_PIXELS: u64 = 256 << 20;

/// Padding around the bounds, in pixels.
const PAD: f32 = 1.0;

/// The outcome of drawing one glyph from the `COLR` table. Its `Debug` prints a drawn glyph's
/// size and byte length, never its pixels or its offsets from the pen.
pub(crate) enum ColrGlyph {
    /// The glyph has no `COLR` paint record (a space, a plain digit): draw its outline.
    NotColor,
    /// Premultiplied sRGB RGBA8, `w * h * 4` bytes, `left` pixels right of the pen and `top`
    /// pixels above the baseline.
    Drawn {
        w: u32,
        h: u32,
        left: i32,
        top: i32,
        rgba: Vec<u8>,
    },
    /// Its box is over [`MAX_SIDE`] pixels on a side; nothing was allocated for it.
    TooBig,
    /// It has a paint record but could not be drawn faithfully (the table is unreadable, the
    /// graph is broken, degraded or over the paint budget, or it painted nothing): fall back
    /// to the outline.
    Failed,
}

impl fmt::Debug for ColrGlyph {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ColrGlyph::NotColor => f.write_str("NotColor"),
            ColrGlyph::Drawn { w, h, rgba, .. } => f
                .debug_struct("Drawn")
                .field("w", w)
                .field("h", h)
                .field("len", &rgba.len())
                .finish_non_exhaustive(),
            ColrGlyph::TooBig => f.write_str("TooBig"),
            ColrGlyph::Failed => f.write_str("Failed"),
        }
    }
}

/// Draws `glyph` of `face` at `px` pixels per em with palette 0 and a black foreground.
pub(crate) fn draw(face: &Face<'_>, glyph: GlyphId, px: f32) -> ColrGlyph {
    let Some(colr) = face.tables().colr else {
        return ColrGlyph::Failed;
    };
    if !colr.contains(glyph) {
        return ColrGlyph::NotColor;
    }
    // Both walks below (the bounds pass and the painting) would visit a shared-subtree bomb
    // exponentially often, and nothing can stop them once started.
    let raw = face
        .raw_face()
        .table(ttf_parser::Tag::from_bytes(b"COLR"))
        .unwrap_or_default();
    let Some(visits) = super::budget::visits(raw, glyph) else {
        return ColrGlyph::Failed;
    };
    let scale = px / f32::from(face.units_per_em());
    if !(scale.is_finite() && scale > 0.0) {
        return ColrGlyph::Failed;
    }
    let bounds = colr
        .clip_box(glyph, face.variation_coordinates())
        .or_else(|| painted_bounds(face, glyph));
    let Some(bounds) = bounds else {
        return ColrGlyph::Failed;
    };
    let Some(placed) = Placement::new(bounds, scale) else {
        return ColrGlyph::Failed;
    };
    if placed.w > MAX_SIDE || placed.h > MAX_SIDE {
        return ColrGlyph::TooBig;
    }
    // A paint can cost a pass over every pixel: a graph within the visit budget can still be
    // too slow on a large canvas.
    if visits.saturating_mul(u64::from(placed.w) * u64::from(placed.h)) > MAX_PAINT_PIXELS {
        return ColrGlyph::Failed;
    }
    let to_px = Affine {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: -scale,
        e: -placed.left as f32,
        f: placed.top as f32,
    };
    let mut raster = ColrRaster::new(placed.w, placed.h, to_px).with_outlines(face);
    if face
        .paint_color_glyph(glyph, PALETTE, FOREGROUND, &mut raster)
        .is_none()
        || raster.degraded()
    {
        return ColrGlyph::Failed;
    }
    let rgba = raster.finish();
    // ttf-parser stops quietly at a paint it cannot read; a glyph left blank by that is
    // broken, not empty by design.
    if rgba.is_empty() || rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        return ColrGlyph::Failed;
    }
    ColrGlyph::Drawn {
        w: placed.w,
        h: placed.h,
        left: placed.left,
        top: placed.top,
        rgba,
    }
}

/// A pixel box relative to the pen: `left` right of it, `top` above the baseline. Its `Debug`
/// prints the size only.
#[derive(PartialEq)]
struct Placement {
    w: u32,
    h: u32,
    left: i32,
    top: i32,
}

impl fmt::Debug for Placement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Placement")
            .field("w", &self.w)
            .field("h", &self.h)
            .finish_non_exhaustive()
    }
}

impl Placement {
    /// `bounds` in font units (y up) at `scale` pixels per unit, rounded outward and padded.
    /// `None` when it is empty or not finite.
    fn new(bounds: ClipBox, scale: f32) -> Option<Placement> {
        let left = (bounds.x_min * scale).floor() - PAD;
        let right = (bounds.x_max * scale).ceil() + PAD;
        let top = (bounds.y_max * scale).ceil() + PAD;
        let bottom = (bounds.y_min * scale).floor() - PAD;
        let (w, h) = (right - left, top - bottom);
        // Past this the box is not a glyph anyone draws; it also keeps the casts exact.
        let sane = |v: f32| v.is_finite() && v.abs() < 1e7;
        if ![left, right, top, bottom].into_iter().all(sane) || w <= 2.0 * PAD || h <= 2.0 * PAD {
            return None;
        }
        Some(Placement {
            w: w as u32,
            h: h as u32,
            left: left as i32,
            top: top as i32,
        })
    }
}

/// The union of the bounding boxes of the outlines `glyph`'s paint graph uses, in font units,
/// or `None` when it uses none.
fn painted_bounds(face: &Face<'_>, glyph: GlyphId) -> Option<ClipBox> {
    let mut pass = Bounds {
        face,
        transforms: vec![Affine::IDENTITY],
        ignored: 0,
        union: None,
    };
    face.paint_color_glyph(glyph, PALETTE, FOREGROUND, &mut pass)?;
    pass.union
}

/// A [`Painter`] that paints nothing and only collects outline bounds.
struct Bounds<'f, 'a> {
    face: &'f Face<'a>,
    transforms: Vec<Affine>,
    /// Transforms past [`MAX_DEPTH`], still waiting for their pops.
    ignored: usize,
    union: Option<ClipBox>,
}

impl Bounds<'_, '_> {
    fn add(&mut self, x: f32, y: f32) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let u = self.union.get_or_insert(ClipBox {
            x_min: x,
            y_min: y,
            x_max: x,
            y_max: y,
        });
        u.x_min = u.x_min.min(x);
        u.y_min = u.y_min.min(y);
        u.x_max = u.x_max.max(x);
        u.y_max = u.y_max.max(y);
    }
}

impl<'a> Painter<'a> for Bounds<'_, '_> {
    fn outline_glyph(&mut self, glyph_id: GlyphId) {
        let Some(b) = self.face.glyph_bounding_box(glyph_id) else {
            return;
        };
        let t = self.transforms.last().copied().unwrap_or(Affine::IDENTITY);
        let (x0, y0, x1, y1) = (
            f32::from(b.x_min),
            f32::from(b.y_min),
            f32::from(b.x_max),
            f32::from(b.y_max),
        );
        for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            let (px, py) = t.apply(x, y);
            self.add(px, py);
        }
    }

    fn paint(&mut self, _: Paint<'a>) {}

    fn push_clip(&mut self) {}

    fn push_clip_box(&mut self, _: ClipBox) {}

    fn pop_clip(&mut self) {}

    fn push_layer(&mut self, _: CompositeMode) {}

    fn pop_layer(&mut self) {}

    fn push_transform(&mut self, transform: Transform) {
        if self.ignored > 0 || self.transforms.len() > MAX_DEPTH {
            self.ignored += 1;
            return;
        }
        let current = self.transforms.last().copied().unwrap_or(Affine::IDENTITY);
        self.transforms
            .push(current.compose(Affine::from(transform)));
    }

    fn pop_transform(&mut self) {
        if self.ignored > 0 {
            self.ignored -= 1;
        } else if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }
}

#[cfg(test)]
mod tests;
