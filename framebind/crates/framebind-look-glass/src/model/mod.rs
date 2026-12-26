//! The model fitted to Apple's glass on macOS 27.3: its numbers at the
//! five anchors of the transparency slider (0, the clear end, to 1, the most tinted) and the two
//! size classes, per mode and material. The fit runs through the renderer's own blur ladder
//! (`framebind-render`'s `glass/levels.rs`), so the lengths are the ones it draws nearest to Apple's captures:
//! flat colours, edges, lines and text under shapes 24 to 300 dp tall. It was measured in px at 2x on
//! sRGB-encoded values: each length here is that value halved, once, to dp; the tone, the mix and the
//! rim's levels are as fitted.
//!
//! What the numbers say. A small surface shows a part of the content as it is, over a wide blur, and
//! that part goes as the slider rises. A large one shows no content as it is: its sharp read is a blur
//! of 5.3 dp, in which no word can be read, over a wider one. Clear is the same at every size and in
//! both modes: the content as it is over a light blur of 2.6 dp, and a wide blur at the tinted end.

use framebind_core::{GlassMaterial, GlassModel, GlassRim};

/// What the rows of one mode, material and size share: the two reads, the lens and the rim's shape.
struct Shape {
    /// The blurred read's and the sharp read's sigma, dp.
    blur_dp: f32,
    sharp_dp: f32,
    /// The lens's band and curve: a fraction of the shorter side and a cap in dp.
    lens: [(f32, f32); 2],
    /// How far in the rim's line and glow fall to 1/e, dp.
    line_dp: f32,
    glow_dp: f32,
}

/// The rim's fall-off toward the sides, the same in every fit: the power of the edge normal's upright
/// part, and what the straight sides keep. Apple's captures show a line of 2 to 4 levels there.
const SIDE_POWER: f32 = 8.0;
const SIDE_FLOOR: f32 = 0.1;

impl Shape {
    /// One row: the tone (q0, q1, q2, s), the mix (a_dark, a_light) and the rim's levels (c_line,
    /// c_glow, c_line_dark, c_glow_dark).
    const fn row(&self, tone: [f32; 4], mix: [f32; 2], c: [f32; 4]) -> GlassModel {
        let rim = GlassRim::new(
            [c[0], c[2]],
            [c[1], c[3]],
            self.line_dp,
            self.glow_dp,
            SIDE_POWER,
            SIDE_FLOOR,
        );
        GlassModel::new(tone, mix, self.blur_dp, self.sharp_dp, self.lens, rim)
    }
}

/// Regular's lens: B = min(0.34 h, 80 px at 2x), L = min(0.22 h, 37 px at 2x). It bends the sharp read
/// only.
const REGULAR_LENS: [(f32, f32); 2] = [(0.34, 40.0), (0.22, 18.5)];
/// Clear's lens: B = min(0.46 h, 87 px at 2x), L = min(0.32 h, 35 px at 2x).
const CLEAR_LENS: [(f32, f32); 2] = [(0.46, 43.5), (0.32, 17.5)];

const DARK_SMALL: Shape = Shape {
    blur_dp: 16.0,
    sharp_dp: 0.5,
    lens: REGULAR_LENS,
    line_dp: 0.5,
    glow_dp: 3.0,
};
const DARK_LARGE: Shape = Shape {
    blur_dp: 34.0,
    sharp_dp: 5.3,
    ..DARK_SMALL
};
const LIGHT_SMALL: Shape = Shape {
    line_dp: 1.0,
    glow_dp: 6.0,
    ..DARK_SMALL
};
const LIGHT_LARGE: Shape = Shape {
    blur_dp: 19.0,
    sharp_dp: 5.3,
    ..LIGHT_SMALL
};

/// Dark Regular: the five slider anchors, each `[small, large]`.
const DARK_REGULAR: [[GlassModel; 2]; 5] = [
    // Slider 0.
    [
        DARK_SMALL.row(
            [0.128, 0.958, -0.362, 1.104],
            [1.0, 0.34],
            [37.1, 5.7, 27.8, 8.2],
        ),
        DARK_LARGE.row(
            [0.117, 0.934, -0.476, 0.974],
            [0.67, 0.53],
            [33.2, 0.0, 22.3, 18.3],
        ),
    ],
    // Slider 0.25.
    [
        DARK_SMALL.row(
            [0.126, 0.974, -0.376, 1.081],
            [0.74, 0.16],
            [39.8, 3.4, 23.9, 11.5],
        ),
        DARK_LARGE.row(
            [0.124, 0.916, -0.516, 0.981],
            [0.57, 0.4],
            [26.1, 7.8, 37.5, 3.2],
        ),
    ],
    // Slider 0.5.
    [
        DARK_SMALL.row(
            [0.126, 0.97, -0.373, 1.092],
            [0.5, 0.05],
            [38.1, 4.8, 25.6, 10.1],
        ),
        DARK_LARGE.row(
            [0.117, 0.941, -0.581, 0.919],
            [0.46, 0.27],
            [36.4, 0.0, 20.6, 16.9],
        ),
    ],
    // Slider 0.75.
    [
        DARK_SMALL.row(
            [0.111, 0.736, -0.289, 0.8],
            [0.25, 0.02],
            [50.8, 2.6, 14.7, 10.7],
        ),
        DARK_LARGE.row(
            [0.12, 0.641, -0.375, 0.751],
            [0.27, 0.25],
            [38.2, 8.8, 24.3, 0.0],
        ),
    ],
    // Slider 1.
    [
        DARK_SMALL.row(
            [0.121, 0.528, -0.225, 0.494],
            [0.07, 0.0],
            [65.7, 0.0, 0.0, 12.6],
        ),
        DARK_LARGE.row(
            [0.127, 0.467, -0.26, 0.502],
            [0.06, 0.11],
            [52.7, 0.0, 8.9, 9.4],
        ),
    ],
];

/// Light Regular: the five slider anchors, each `[small, large]`.
const LIGHT_REGULAR: [[GlassModel; 2]; 5] = [
    // Slider 0.
    [
        LIGHT_SMALL.row(
            [0.401, 0.626, -0.037, 1.058],
            [0.33, 1.0],
            [10.9, 0.0, 60.8, 0.0],
        ),
        LIGHT_LARGE.row(
            [0.4, 0.741, -0.136, 0.959],
            [0.38, 0.62],
            [4.1, 0.0, 76.2, 0.0],
        ),
    ],
    // Slider 0.25.
    [
        LIGHT_SMALL.row(
            [0.46, 0.557, -0.025, 0.85],
            [0.16, 0.75],
            [10.2, 0.0, 64.7, 0.0],
        ),
        LIGHT_LARGE.row(
            [0.466, 0.661, -0.131, 0.862],
            [0.28, 0.6],
            [7.8, 0.0, 70.9, 0.0],
        ),
    ],
    // Slider 0.5.
    [
        LIGHT_SMALL.row(
            [0.521, 0.502, -0.032, 0.773],
            [0.06, 0.51],
            [10.5, 0.0, 62.3, 0.0],
        ),
        LIGHT_LARGE.row(
            [0.529, 0.596, -0.125, 0.759],
            [0.17, 0.4],
            [5.5, 0.0, 80.2, 0.0],
        ),
    ],
    // Slider 0.75.
    [
        LIGHT_SMALL.row(
            [0.61, 0.397, -0.014, 0.577],
            [0.02, 0.25],
            [10.5, 0.0, 67.6, 0.0],
        ),
        LIGHT_LARGE.row(
            [0.628, 0.464, -0.097, 0.661],
            [0.14, 0.3],
            [7.2, 0.0, 81.1, 0.0],
        ),
    ],
    // Slider 1.
    [
        LIGHT_SMALL.row(
            [0.698, 0.322, -0.027, 0.465],
            [0.02, 0.02],
            [8.6, 0.0, 77.6, 0.0],
        ),
        LIGHT_LARGE.row(
            [0.722, 0.346, -0.07, 0.556],
            [0.08, 0.08],
            [4.2, 0.0, 101.3, 0.0],
        ),
    ],
];

/// Clear's tone, at every size and slider value, in both modes: Apple draws it the same in light and
/// dark.
const CLEAR_TONE: [f32; 4] = [0.124, 0.962, -0.01, 0.938];

/// One anchor of Clear, `[small, large]`: the mix, the two reads' sigmas in dp and the part of the
/// lens's bend the blurred read takes. The sizes differ in the rim's levels alone.
const fn clear(mix: [f32; 2], blur_dp: f32, sharp_dp: f32, blur_bend: f32) -> [GlassModel; 2] {
    let shape = Shape {
        blur_dp,
        sharp_dp,
        lens: CLEAR_LENS,
        line_dp: 0.5,
        glow_dp: 3.0,
    };
    let small = shape.row(CLEAR_TONE, mix, [23.5, 0.0, 141.5, 40.2]);
    let large = shape.row(CLEAR_TONE, mix, [21.3, 0.0, 152.0, 36.7]);
    [
        small.with_blur_bend(blur_bend),
        large.with_blur_bend(blur_bend),
    ]
}

/// Clear, dark and light: the five slider anchors, each `[small, large]`.
const CLEAR: [[GlassModel; 2]; 5] = [
    // Slider 0.
    clear([1.0, 1.0], 2.6, 0.5, 1.0),
    // Slider 0.25.
    clear([0.7, 0.7], 2.6, 0.5, 1.0),
    // Slider 0.5.
    clear([0.48, 0.48], 2.6, 0.5, 1.0),
    // Slider 0.75.
    clear([0.54, 0.54], 17.0, 2.0, 0.0),
    // Slider 1.
    clear([0.3, 0.3], 19.0, 9.0, 0.0),
];

/// The slider's five anchors.
#[cfg(test)]
pub(crate) const ANCHORS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

/// `model` with no lens and no rim light: the `Blur` material's form of a Regular anchor.
const fn flat(mut model: GlassModel) -> GlassModel {
    model.lens = [(0.0, 0.0); 2];
    model.rim.line = [0.0; 2];
    model.rim.glow = [0.0; 2];
    model
}

/// The table's anchors of `material` in the mode, each `[small, large]`. `Blur` is Regular's with
/// the lens's B and L and the rim's four levels at 0: the tone and the blur only.
pub(crate) fn anchors(dark: bool, material: GlassMaterial) -> [[GlassModel; 2]; 5] {
    let regular = if dark { DARK_REGULAR } else { LIGHT_REGULAR };
    match material {
        GlassMaterial::Clear => CLEAR,
        GlassMaterial::Blur => regular.map(|pair| pair.map(flat)),
        _ => regular,
    }
}

/// One anchor of the glass in an inactive window: a tone over one blurred read, with no lens, no part
/// of the content as it is and no light at the rim.
const fn inactive(tone: [f32; 4], blur_dp: f32) -> GlassModel {
    GlassModel::new(
        tone,
        [0.0; 2],
        blur_dp,
        0.0,
        [(0.0, 0.0); 2],
        GlassRim::NONE,
    )
}

/// Dark Regular in an inactive window, fitted to captures at the slider's 0, 0.5 and 1, each `[small,
/// large]`. The mean error is 2 levels; the largest is 2 on a grey and 25 on a
/// colour, a full green at 0 and 0.5.
const DARK_INACTIVE: [[GlassModel; 2]; 3] = [
    [
        inactive([0.082, 1.021, -0.397, 1.094], 5.0),
        inactive([0.081, 1.016, -0.547, 0.947], 8.0),
    ],
    [
        inactive([0.083, 1.019, -0.397, 1.09], 10.0),
        inactive([0.081, 1.011, -0.646, 0.94], 12.5),
    ],
    [
        inactive([0.101, 0.542, -0.229, 0.502], 15.5),
        inactive([0.099, 0.543, -0.356, 0.416], 16.5),
    ],
];

/// Light Regular in an inactive window, as [`DARK_INACTIVE`]: the tone is one at every size. The mean
/// error is 1 to 2 levels; the largest is 1 on a grey and 18 on a colour, a full blue at 0.
const LIGHT_INACTIVE: [[GlassModel; 2]; 3] = [
    [
        inactive([0.403, 0.552, -0.031, 1.133], 7.5),
        inactive([0.403, 0.552, -0.031, 1.133], 10.0),
    ],
    [
        inactive([0.522, 0.448, -0.03, 0.802], 11.5),
        inactive([0.522, 0.448, -0.03, 0.802], 13.5),
    ],
    [
        inactive([0.701, 0.279, -0.017, 0.471], 15.5),
        inactive([0.701, 0.279, -0.017, 0.471], 15.5),
    ],
];

/// Clear in an inactive window, `[small, large]`, at every slider value: its tone does not move with
/// the slider, and its blur is captured at 0.5 alone. Unlike the active Clear it is one glass in dark
/// and another in light.
const fn clear_inactive(dark: bool) -> [GlassModel; 2] {
    let tone = if dark {
        [0.099, 0.693, 0.018, 0.953]
    } else {
        [0.279, 0.694, -0.018, 0.798]
    };
    [inactive(tone, 11.5), inactive(tone, 19.5)]
}

/// [`anchors`] for a window that is not the active one, as macOS 27.3 draws its glass there. `Blur`,
/// which Apple does not have, is Regular's.
pub(crate) fn inactive_anchors(dark: bool, material: GlassMaterial) -> [[GlassModel; 2]; 5] {
    if matches!(material, GlassMaterial::Clear) {
        return [clear_inactive(dark); 5];
    }
    let [low, middle, high] = if dark { DARK_INACTIVE } else { LIGHT_INACTIVE };
    let between =
        |a: [GlassModel; 2], b: [GlassModel; 2]| [0, 1].map(|size| a[size].mix(b[size], 0.5));
    [
        low,
        between(low, middle),
        middle,
        between(middle, high),
        high,
    ]
}

/// Apple's glass of `material` in dark or light at `slider` (0, the clear end, to 1, the most
/// tinted; outside it the nearer end, NaN the clear end): the small and the large model, each
/// mixed linearly between the two anchors around the slider. For the tests: a widget mixes through
/// `GlassTokens::at`.
#[cfg(test)]
pub(crate) fn glass_model(dark: bool, material: GlassMaterial, slider: f32) -> [GlassModel; 2] {
    let at = anchors(dark, material);
    let slider = if slider.is_nan() {
        0.0
    } else {
        slider.clamp(0.0, 1.0)
    };
    // The anchor at or under the slider, and the share of the way to the next.
    let low = ANCHORS[..4].iter().rposition(|&a| a <= slider).unwrap_or(0);
    let share = (slider - ANCHORS[low]) / (ANCHORS[low + 1] - ANCHORS[low]);
    [0, 1].map(|size| at[low][size].mix(at[low + 1][size], share))
}

#[cfg(test)]
mod tests;
