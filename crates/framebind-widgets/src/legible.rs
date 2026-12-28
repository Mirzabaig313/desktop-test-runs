//! Glass that keeps the labels on it legible, whatever lies behind it.
//!
//! The framework does not read pixels back from the GPU, so it does not know what is behind the
//! glass. It therefore moves the glass toward dark or toward light, as little as the least legible
//! backdrop needs. A plain page looks the same as before, and a bright one in the dark theme dims.

use framebind_core::{GlassModel, Rgba};

use crate::hover::to_light;
use crate::look::{ratio_of_luminances, relative_luminance};
use crate::material::{Surface, ToneLayer};

/// WCAG 2.2 asks for 3:1 for icons and large text. A little more covers the backdrops between the
/// ones that are checked and the rounding to 8 bits.
const LABEL_CONTRAST: f32 = 3.1;

/// The channel values of the backdrops that are checked, in every combination.
const LEVELS: [f32; 3] = [0.0, 0.5, 1.0];

/// Finds the share to 1/256.
const STEPS: u32 = 8;

/// How far from black or from white the tone may be that the glass moves toward.
const PLAIN_END: f32 = 0.2;

const CLEAR: Rgba = Rgba(0, 0, 0, 0);

/// Holds the glass of `surface` to what `ink` can be read on, also under the fill `hover`. Plain
/// fills do not change, nor does glass that is legible already. This runs when the theme, the
/// material or the glass level changes, not in a frame.
///
/// The glass moves to the side on which `ink` reads better. If a grey or a see-through ink reaches
/// the contrast on neither side, the glass becomes a flat fill of the better one. A `hover` that is
/// not legible even there is ignored: the app has to fix it.
pub(crate) fn legible(surface: Surface, ink: Rgba, hover: Rgba) -> Surface {
    match surface {
        Surface::Glass(mut style) => {
            style.small = held(style.small, ink, hover);
            style.large = held(style.large, ink, hover);
            Surface::Glass(style)
        }
        plain @ Surface::Plain(..) => plain,
    }
}

#[derive(Clone, Copy)]
enum Side {
    Dark,
    Light,
}

/// Moves `model` toward its plain tone by the least share that keeps `ink` legible.
fn held(model: GlassModel, ink: Rgba, hover: Rgba) -> GlassModel {
    let [q0, q1, q2, _] = model.tone;
    let toward = |grey: f32, alpha: f32| {
        let layer = ToneLayer {
            grey,
            alpha,
            strength: 1.0,
        };
        layer.on(model)
    };
    let dark = q0.clamp(0.0, PLAIN_END);
    let light = (q0 + q1 + q2).clamp(1.0 - PLAIN_END, 1.0);
    let on_dark = least_contrast(&toward(dark, 1.0), ink, CLEAR, Side::Dark);
    let on_light = least_contrast(&toward(light, 1.0), ink, CLEAR, Side::Light);
    let (grey, side) = if on_dark >= on_light {
        (dark, Side::Dark)
    } else {
        (light, Side::Light)
    };
    let reads = |model: &GlassModel, fill: Rgba, side: Side| {
        least_contrast(model, ink, fill, side) >= LABEL_CONTRAST
    };
    let hover = if reads(&toward(grey, 1.0), hover, side) {
        hover
    } else {
        CLEAR
    };
    let holds =
        |model: &GlassModel, side: Side| reads(model, CLEAR, side) && reads(model, hover, side);
    if holds(&model, Side::Dark) || holds(&model, Side::Light) {
        return model;
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..STEPS {
        let middle = (low + high) / 2.0;
        if holds(&toward(grey, middle), side) {
            high = middle;
        } else {
            low = middle;
        }
    }
    toward(grey, high)
}

/// The least contrast of `ink` over all backdrops, on glass of `model` under `fill`. It is below 1
/// when the glass is on the wrong side of the ink. Glass that changes sides between two backdrops
/// has the ink's own colour somewhere between them.
fn least_contrast(model: &GlassModel, ink: Rgba, fill: Rgba, side: Side) -> f32 {
    let laid = |top: Rgba, under: f32| {
        let share = f32::from(top.3) / 255.0;
        relative_luminance(top) * share + under * (1.0 - share)
    };
    let mut least = f32::INFINITY;
    for r in LEVELS {
        for g in LEVELS {
            for b in LEVELS {
                let under = laid(fill, toned_luminance(model.tone, [r, g, b]));
                let label = laid(ink, under);
                let ratio = ratio_of_luminances(label, under);
                let right_side = match side {
                    Side::Dark => label >= under,
                    Side::Light => label <= under,
                };
                least = least.min(if right_side { ratio } else { 1.0 / ratio });
            }
        }
    }
    least
}

/// The luminance of the glass over `backdrop` (sRGB-encoded, 0 to 1), by the formula of the glass
/// shader.
fn toned_luminance([q0, q1, q2, s]: [f32; 4], backdrop: [f32; 3]) -> f32 {
    const WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
    let sum = |c: [f32; 3]| c[0] * WEIGHTS[0] + c[1] * WEIGHTS[1] + c[2] * WEIGHTS[2];
    let y = sum(backdrop);
    let tone = q0 + q1 * y + q2 * y * y;
    sum(backdrop.map(|c| to_light((tone + s * (c - y)).clamp(0.0, 1.0))))
}
