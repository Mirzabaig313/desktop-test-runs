//! The 28 `COLR` composite modes (§"Format 32: PaintComposite"), as defined by W3C
//! Compositing and Blending Level 1: Porter-Duff operators (§9.1) and the separable (§10.1)
//! and non-separable (§10.2) blend modes, the latter composed source-over (§5.1).
//!
//! Pixels are premultiplied sRGB. The spec asks for linear-light compositing; like browsers
//! and Skia for COLRv1, we composite the sRGB values as they are (see `gradient`).

use read_fonts::model::glyph::color::CompositeMode;

use super::canvas::{Canvas, Pixel};

/// Composites `src` onto `dst` with `mode`, pixel by pixel. The canvases have the same size.
pub(super) fn composite_canvas(mode: CompositeMode, src: &Canvas, dst: &mut Canvas) {
    for (d, s) in dst.pixels_mut().iter_mut().zip(src.pixels()) {
        *d = composite(mode, *s, *d);
    }
}

/// `src` composited onto `dst` (both premultiplied).
pub(super) fn composite(mode: CompositeMode, src: Pixel, dst: Pixel) -> Pixel {
    use CompositeMode as M;
    let (sa, da) = (src[3], dst[3]);
    // Porter-Duff: co = Fa·cs + Fb·cb, αo = Fa·αs + Fb·αb (§9.1).
    let porter_duff = |fa: f32, fb: f32| -> Pixel {
        let mut out = [0.0; 4];
        for c in 0..4 {
            out[c] = fa * src[c] + fb * dst[c];
        }
        out
    };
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
