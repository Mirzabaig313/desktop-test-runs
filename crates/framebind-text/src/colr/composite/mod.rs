//! The 28 `COLR` composite modes (§"Format 32: PaintComposite"), as defined by W3C
//! Compositing and Blending Level 1: Porter-Duff operators (§9.1) and the separable (§10.1)
//! and non-separable (§10.2) blend modes, the latter composed source-over (§5.1).
//!
//! Pixels are premultiplied sRGB. The spec asks for linear-light compositing; like browsers
//! and Skia for COLRv1, we composite the sRGB values as they are (see `gradient`).

use read_fonts::model::glyph::color::CompositeMode;

use super::area::Area;
use super::canvas::{CLEAR, Canvas, Pixel};

/// The box in which compositing `src` onto `dst` with `mode` can change a pixel of `dst`, when
/// `src` is [`CLEAR`] outside its canvas. Past the inked boxes of both, every mode leaves clear
/// pixels clear.
pub(super) fn changed(mode: CompositeMode, src: &Canvas, dst: &Canvas) -> Area {
    let area = if keeps_backdrop(mode) {
        src.inked()
    } else {
        src.inked().around(dst.inked())
    };
    area.within(dst.area())
}

/// Whether a clear source pixel leaves the backdrop as it is, to the bit. `Plus` holds a channel
/// that rounding left above 1 to 1, and the non-separable modes divide by differences that can be
/// zero, so those two are worked out wherever either canvas has ink.
fn keeps_backdrop(mode: CompositeMode) -> bool {
    use CompositeMode as M;
    !matches!(
        mode,
        M::Clear
            | M::Unknown
            | M::Src
            | M::SrcIn
            | M::DestIn
            | M::SrcOut
            | M::DestAtop
            | M::Plus
            | M::HslHue
            | M::HslSaturation
            | M::HslColor
            | M::HslLuminosity
    )
}

/// What compositing costs for each pixel, in the measure of [`super::px_work`]: a blend mode divides
/// by both alphas, and two of the non-separable ones order the channels.
pub(super) fn px_work(mode: CompositeMode) -> u64 {
    use CompositeMode as M;
    match mode {
        M::SrcOver => 2,
        M::HslHue | M::HslSaturation => 36,
        M::Clear
        | M::Src
        | M::Dest
        | M::DestOver
        | M::SrcIn
        | M::DestIn
        | M::SrcOut
        | M::DestOut
        | M::SrcAtop
        | M::DestAtop
        | M::Xor
        | M::Plus
        | M::Unknown => 9,
        _ => 18,
    }
}

/// Composites `src` onto `dst` with `mode`, pixel by pixel, in the box [`changed`] gives. `src` is
/// clear outside its canvas.
pub(super) fn composite_canvas(mode: CompositeMode, src: &Canvas, dst: &mut Canvas) {
    let area = changed(mode, src, dst);
    dst.ink(area);
    let inked = src.inked().within(area);
    for y in area.rows() {
        let row = dst.row_mut(y, area);
        if !inked.rows().contains(&y) {
            composite_clear(mode, row);
            continue;
        }
        let (before, rest) = row.split_at_mut((inked.left() - area.left()) as usize);
        let (under, after) = rest.split_at_mut(inked.width() as usize);
        composite_clear(mode, before);
        composite_row(mode, src.row(y, inked), under);
        composite_clear(mode, after);
    }
}

/// Composites the pixels of `src` onto those of `dst`, which are as many, with `mode`.
fn composite_row(mode: CompositeMode, src: &[Pixel], dst: &mut [Pixel]) {
    let pixels = dst.iter_mut().zip(src);
    if mode == CompositeMode::SrcOver {
        // Most layers. A loop of its own, which does not look at the mode for each pixel.
        for (d, s) in pixels {
            *d = porter_duff(*s, 1.0, *d, 1.0 - s[3]);
        }
        return;
    }
    let keeps = keeps_backdrop(mode);
    for (d, s) in pixels {
        // Two clear pixels give a clear one.
        if *s != CLEAR || !(keeps || *d == CLEAR) {
            *d = composite(mode, *s, *d);
        }
    }
}

/// Composites clear pixels onto `row` with `mode`.
fn composite_clear(mode: CompositeMode, row: &mut [Pixel]) {
    for d in row {
        *d = composite(mode, CLEAR, *d);
    }
}

/// `src` composited onto `dst` (both premultiplied).
pub(super) fn composite(mode: CompositeMode, src: Pixel, dst: Pixel) -> Pixel {
    use CompositeMode as M;
    let (sa, da) = (src[3], dst[3]);
    let porter_duff = |fa, fb| porter_duff(src, fa, dst, fb);
    let separable = |b: fn(f32, f32) -> f32| {
        let (cs, cb) = (unpremultiply(src), unpremultiply(dst));
        blend(
            src,
            dst,
            [b(cb[0], cs[0]), b(cb[1], cs[1]), b(cb[2], cs[2])],
        )
    };
    let non_separable = |b: fn([f32; 3], [f32; 3]) -> [f32; 3]| {
        blend(src, dst, b(unpremultiply(dst), unpremultiply(src)))
    };
    match mode {
        M::Clear => [0.0; 4],
        M::Src => src,
        M::Dest => dst,
        M::SrcOver => porter_duff(1.0, 1.0 - sa),
        M::DestOver => porter_duff(1.0 - da, 1.0),
        M::SrcIn => porter_duff(da, 0.0),
        M::DestIn => porter_duff(0.0, sa),
        M::SrcOut => porter_duff(1.0 - da, 0.0),
        M::DestOut => porter_duff(0.0, 1.0 - sa),
        M::SrcAtop => porter_duff(da, 1.0 - sa),
        M::DestAtop => porter_duff(1.0 - da, sa),
        M::Xor => porter_duff(1.0 - da, 1.0 - sa),
        // "lighter": the sum, clamped.
        M::Plus => {
            let mut out = porter_duff(1.0, 1.0);
            for c in &mut out {
                *c = c.min(1.0);
            }
            out
        }
        M::Screen => separable(screen),
        M::Overlay => separable(|cb, cs| hard_light(cs, cb)),
        M::Darken => separable(f32::min),
        M::Lighten => separable(f32::max),
        M::ColorDodge => separable(color_dodge),
        M::ColorBurn => separable(color_burn),
        M::HardLight => separable(hard_light),
        M::SoftLight => separable(soft_light),
        M::Difference => separable(|cb, cs| (cb - cs).abs()),
        M::Exclusion => separable(|cb, cs| cb + cs - 2.0 * cb * cs),
        M::Multiply => separable(|cb, cs| cb * cs),
        M::HslHue => non_separable(|cb, cs| set_lum(set_sat(cs, sat(cb)), lum(cb))),
        M::HslSaturation => non_separable(|cb, cs| set_lum(set_sat(cb, sat(cs)), lum(cb))),
        M::HslColor => non_separable(|cb, cs| set_lum(cs, lum(cb))),
        M::HslLuminosity => non_separable(|cb, cs| set_lum(cb, lum(cs))),
        // A mode the format does not define is Clear: "If an unrecognized value is
        // encountered, COMPOSITE_CLEAR must be used" (the `COLR` chapter).
        M::Unknown => [0.0; 4],
    }
}

/// Porter-Duff: co = Fa·cs + Fb·cb, αo = Fa·αs + Fb·αb (§9.1).
#[inline]
fn porter_duff(src: Pixel, fa: f32, dst: Pixel, fb: f32) -> Pixel {
    let mut out = CLEAR;
    for c in 0..4 {
        out[c] = fa * src[c] + fb * dst[c];
    }
    out
}

/// A blend result `mixed` = B(Cb, Cs) (straight color) composed source-over (§5.1, premultiplied):
/// co = cs·(1 - αb) + cb·(1 - αs) + αs·αb·B, αo = αs + αb·(1 - αs).
fn blend(src: Pixel, dst: Pixel, mixed: [f32; 3]) -> Pixel {
    let (sa, da) = (src[3], dst[3]);
    let mut out = [0.0; 4];
    for c in 0..3 {
        out[c] = src[c] * (1.0 - da) + dst[c] * (1.0 - sa) + sa * da * mixed[c];
    }
    out[3] = sa + da * (1.0 - sa);
    out
}

/// The straight color of a premultiplied pixel (black where it is transparent).
fn unpremultiply(p: Pixel) -> [f32; 3] {
    if p[3] > 0.0 {
        [p[0] / p[3], p[1] / p[3], p[2] / p[3]]
    } else {
        [0.0; 3]
    }
}

fn screen(cb: f32, cs: f32) -> f32 {
    cb + cs - cb * cs
}

fn hard_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        cb * 2.0 * cs
    } else {
        screen(cb, 2.0 * cs - 1.0)
    }
}

fn color_dodge(cb: f32, cs: f32) -> f32 {
    if cb == 0.0 {
        0.0
    } else if cs >= 1.0 {
        1.0
    } else {
        (cb / (1.0 - cs)).min(1.0)
    }
}

fn color_burn(cb: f32, cs: f32) -> f32 {
    if cb >= 1.0 {
        1.0
    } else if cs <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - cb) / cs).min(1.0)
    }
}

fn soft_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb)
    } else {
        let d = if cb <= 0.25 {
            ((16.0 * cb - 12.0) * cb + 4.0) * cb
        } else {
            cb.sqrt()
        };
        cb + (2.0 * cs - 1.0) * (d - cb)
    }
}

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn clip_color(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut c = c;
    if n < 0.0 {
        for v in &mut c {
            *v = l + (*v - l) * l / (l - n);
        }
    }
    if x > 1.0 {
        for v in &mut c {
            *v = l + (*v - l) * (1.0 - l) / (x - l);
        }
    }
    c
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_color([c[0] + d, c[1] + d, c[2] + d])
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    // Indices of the smallest, middle and largest component.
    let mut order = [0, 1, 2];
    order.sort_by(|&a, &b| c[a].total_cmp(&c[b]));
    let [min, mid, max] = order;
    let mut out = [0.0; 3];
    if c[max] > c[min] {
        out[mid] = (c[mid] - c[min]) * s / (c[max] - c[min]);
        out[max] = s;
    }
    out
}

#[cfg(test)]
mod tests;
