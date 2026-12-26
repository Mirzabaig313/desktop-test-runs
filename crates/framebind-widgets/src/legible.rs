//! Glass that keeps the labels on it legible, whatever lies under it.
//!
//! Apple's small glass turns from light to dark with what lies behind it, and its labels with it.
//! This framework never reads a picture back from the GPU, so it does not know what lies there. In
//! place of the turn the glass is held to the range its labels can be read on: its tone is drawn
//! toward the one it has over black for light labels and over white for dark ones, which is a plain page
//! of its theme with the theme's own labels, as little as the least legible backdrop needs. A plain
//! page looks as it did; a bright one in the dark theme dims, as Apple's guidelines ask of clear glass
//! over bright content.

use framebind_core::{GlassModel, Rgba};

use crate::hover::to_light;
use crate::look::{ratio_of_luminances, relative_luminance};
use crate::material::{Surface, ToneLayer};

/// The contrast a label keeps on the glass: WCAG 2.2's 3:1 for icons and large text, and a little
/// for what lies between the backdrops asked ([`LEVELS`]) and for the rounding to 8 bits.
const LABEL_CONTRAST: f32 = 3.1;

/// The values of each channel of the backdrops asked: every colour made of these.
const LEVELS: [f32; 3] = [0.0, 0.5, 1.0];

/// The steps of the search for the least change: the share is found to 1/256.
const STEPS: u32 = 8;

/// The tone the glass is drawn toward is held to this range, so that a label can be read on it: at
/// most this under a label that reads better on dark, and at least 1 less this under one that reads
/// better on light.
const PLAIN_END: f32 = 0.2;

/// No fill over the glass.
const CLEAR: Rgba = Rgba(0, 0, 0, 0);

/// `surface` with its glass held to what `ink` can be read on ([`LABEL_CONTRAST`]), also under
/// `hover`, the fill a pointer lays between the two. A plain fill is left as it is, and so is a glass
/// on which the ink reads over every backdrop. Worked out when the theme, the material or the level
/// changes, never in a frame.
///
/// The glass goes toward dark or toward light, whichever `ink` reads better on. A middle grey may
/// reach the contrast on neither (an opaque one keeps 2.8:1 at least), and neither may a see-through
/// ink: the glass is then a flat fill of the better of the two, the best there is. A `hover` that `ink`
/// cannot be read on even there, as an opaque one may be, is the app's to put right and changes nothing.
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

/// Which side of a label the glass under it is on.
#[derive(Clone, Copy)]
enum Side {
    Dark,
    Light,
}

/// `model` drawn toward its plain tone by the least share that keeps `ink` legible on it, with
/// nothing between the two and with `hover`.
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

/// The least contrast of `ink` on glass of `model` with `fill` over it, over every backdrop asked,
/// with the glass on `side` of the ink. Under 1 where it is on the other side: glass that is darker
/// than the ink over one backdrop and lighter over the next has its very colour over one between them.
fn least_contrast(model: &GlassModel, ink: Rgba, fill: Rgba, side: Side) -> f32 {
    // The renderer blends in linear light.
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

/// The luminance of the glass's tone curve over `backdrop` (sRGB-encoded, 0 to 1), as the glass
/// shader draws it: a curve on the luma, and what is left of the chroma.
fn toned_luminance([q0, q1, q2, s]: [f32; 4], backdrop: [f32; 3]) -> f32 {
    const WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
    let sum = |c: [f32; 3]| c[0] * WEIGHTS[0] + c[1] * WEIGHTS[1] + c[2] * WEIGHTS[2];
    let y = sum(backdrop);
    let tone = q0 + q1 * y + q2 * y * y;
    sum(backdrop.map(|c| to_light((tone + s * (c - y)).clamp(0.0, 1.0))))
}
