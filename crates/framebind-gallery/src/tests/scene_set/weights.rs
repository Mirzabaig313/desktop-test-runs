//! The modelled GPU time of a frame on a Poco X8 Pro: `Σ area(class) × weight(class) + draws × draw
//! weight`. The weights are medians measured with the calibration scenes and hold for that GPU
//! only.
//!
//! A glass surface counts as its fallback quad, plus [`GlassWeights`] for the glass pass.
//! `scripts/glass-weight.sh` prints those two numbers for [`POCO_WEIGHTS`].

use framebind_render::cost::{ClassCost, FrameCost, GlassCost};
use framebind_render::renderer_config::{RendererConfig, RendererStage, StageChoice};

use crate::scene_set::{Config, SceneId};

/// With the clip test, whole quads.
pub(super) const COORDINATES: RendererConfig = RendererConfig::new()
    .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
    .with_stage(RendererStage::ClampedClip, StageChoice::Off)
    .with_stage(RendererStage::OpaquePath, StageChoice::Off);

/// With clamped clips, whole quads.
pub(super) const CLAMPED: RendererConfig = RendererConfig::new()
    .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
    .with_stage(RendererStage::ClampedClip, StageChoice::On)
    .with_stage(RendererStage::OpaquePath, StageChoice::Off);

/// With split opaque quads and a depth test, the default on a device with depth.
pub(super) const OPAQUE: RendererConfig =
    CLAMPED.with_stage(RendererStage::OpaquePath, StageChoice::On);

/// With split opaque quads in runs, the default on a device without depth.
pub(super) const RUNS: RendererConfig = OPAQUE.with_lab_override(true).with_depth(false);

/// The settings that the golden file has a modelled cost for, each with its word there.
pub(super) const MODELLED_STAGES: [(&str, RendererConfig); 4] = [
    ("0b", COORDINATES),
    ("clamp", CLAMPED),
    ("depth", OPAQUE),
    ("runs", RUNS),
];

/// The share by which a frame may cost more under the next setting.
pub(super) const RISE_TOLERANCE: f64 = 0.005;

/// 0 for a scene that costs nothing.
pub(super) fn percent_saved(before_ns: f64, after_ns: f64) -> f64 {
    if before_ns > 0.0 {
        100.0 * (before_ns - after_ns) / before_ns
    } else {
        0.0
    }
}

/// The `values` of each scene's frames at `config`, summed. Uses the light theme, as the cost is
/// the same in both. `place` returns a frame's scene, configuration and theme.
pub(super) fn sum_per_scene<F, const N: usize>(
    frames: &[F],
    config: Config,
    place: impl Fn(&F) -> (&str, Config, bool),
    values: impl Fn(&F) -> [f64; N],
) -> Vec<(&'static str, [f64; N])> {
    let sum = |id: &SceneId| {
        let mut total = [0.0; N];
        for f in frames {
            let (scene, at, dark) = place(f);
            if scene == id.name() && at == config && !dark {
                for (sum, value) in total.iter_mut().zip(values(f)) {
                    *sum += value;
                }
            }
        }
        (id.name(), total)
    };
    SceneId::ALL.iter().map(sum).collect()
}

/// What a shaded area and a draw cost on one GPU.
pub(super) struct Weights {
    /// The classes are in ns per px².
    pub(super) opaque_flat: f64,
    pub(super) blended_plain: f64,
    pub(super) rounded: f64,
    pub(super) shadow: f64,
    pub(super) glyph: f64,
    pub(super) color_glyph: f64,
    pub(super) line: f64,
    pub(super) picture: f64,
    pub(super) outside_clip: f64,
    pub(super) hidden: f64,
    /// In ns.
    pub(super) draw_ns: f64,
    /// `None` until the glass pass is measured. The golden file then says `glass=unweighted`.
    pub(super) glass: Option<GlassWeights>,
}

/// What the glass pass costs on top of the fallback quads, in ns per px².
#[derive(Clone, Copy)]
pub(super) struct GlassWeights {
    /// A pixel that the pass writes before the frame, of the page, the half-size backdrop or a
    /// blur. Measured over one layer, so a page of more layers costs more.
    pub(super) pass: f64,
    /// A pixel composited from the blur, on top of its solid fallback.
    pub(super) composite: f64,
}

/// The page's pixels for each pixel of the half-size backdrop.
const PAGE_PER_BACKDROP: f64 = 4.0;

impl GlassWeights {
    /// In ns, on top of the fallbacks.
    fn modelled_ns(self, glass: &GlassCost) -> f64 {
        let written = (PAGE_PER_BACKDROP + 1.0) * glass.backdrop_area_px + glass.blur_area_px;
        written * self.pass + glass.composite_area_px * self.composite
    }
}

/// Measured on a Mali-G720.
pub(super) const POCO_WEIGHTS: Weights = Weights {
    opaque_flat: 0.01638,
    blended_plain: 0.06842,
    rounded: 0.07153,
    shadow: 0.28753,
    glyph: 0.03423,
    // Not measured: no calibration scene draws colour glyphs, so this is the weight of grey ones.
    color_glyph: 0.03423,
    line: 0.17897,
    // Not measured: the weight of a rounded quad, which has the same coverage code.
    picture: 0.07153,
    // An upper bound: the fragment runs the clip test and is discarded.
    outside_clip: 0.06842,
    // A lower bound: the depth test rejects the fragment before it is shaded.
    hidden: 0.0,
    draw_ns: 375.5,
    // `scripts/glass-weight.sh` prints this line.
    glass: Some(GlassWeights {
        pass: 0.414_61,
        composite: 0.281_29,
    }),
};

impl Weights {
    /// In ns.
    pub(super) fn modelled_ns(&self, cost: &FrameCost) -> f64 {
        let classes = [
            (cost.opaque_flat, self.opaque_flat),
            (cost.blended_plain, self.blended_plain),
            (cost.rounded, self.rounded),
            (cost.shadow, self.shadow),
            (cost.glyph, self.glyph),
            (cost.color_glyph, self.color_glyph),
            (cost.line, self.line),
            (cost.picture, self.picture),
            (cost.outside_clip, self.outside_clip),
            (cost.hidden, self.hidden),
        ];
        let area_ns: f64 = classes
            .iter()
            .map(|(class, weight)| class.area_px * weight)
            .sum();
        let glass_ns = self.glass.map_or(0.0, |w| w.modelled_ns(&cost.glass));
        area_ns + cost.draws as f64 * self.draw_ns + glass_ns
    }

    /// The ns that one more px² in each of the glass areas costs.
    pub(super) fn glass_weight_sum(&self) -> f64 {
        let mut glass = GlassCost::new();
        glass.backdrop_area_px = 1.0;
        glass.blur_area_px = 1.0;
        glass.composite_area_px = 1.0;
        self.glass.map_or(0.0, |w| w.modelled_ns(&glass))
    }

    /// The ns that one px² in every class costs.
    pub(super) fn area_weight_sum(&self) -> f64 {
        self.opaque_flat
            + self.blended_plain
            + self.rounded
            + self.shadow
            + self.glyph
            + self.color_glyph
            + self.line
            + self.picture
            + self.outside_clip
            + self.hidden
    }
}

pub(super) fn modelled_ns(cost: &FrameCost) -> f64 {
    POCO_WEIGHTS.modelled_ns(cost)
}

#[test]
fn a_glass_weight_adds_to_the_fallbacks() {
    let mut cost = FrameCost::new();
    cost.rounded = ClassCost::new(1, 100.0);
    cost.glass.backdrop_area_px = 10.0;
    cost.glass.blur_area_px = 6.0;
    cost.glass.composite_area_px = 100.0;
    let none = Weights {
        glass: None,
        ..POCO_WEIGHTS
    };
    let solid = none.modelled_ns(&cost);
    assert!((solid - 7.153).abs() < 1e-9);
    let weighted = Weights {
        glass: Some(GlassWeights {
            pass: 0.5,
            composite: 0.25,
        }),
        ..POCO_WEIGHTS
    };
    // 40 pixels of the page, 10 of the backdrop and 6 of the blur, then the surface.
    assert!((weighted.modelled_ns(&cost) - solid - 28.0 - 25.0).abs() < 1e-9);
    assert!((weighted.glass_weight_sum() - 3.25).abs() < 1e-9);
    assert_eq!(none.glass_weight_sum(), 0.0);
}

#[test]
fn each_class_and_each_draw_adds_its_weight() {
    let mut cost = FrameCost::new();
    assert_eq!(modelled_ns(&cost), 0.0);
    cost.draws = 2;
    assert!((modelled_ns(&cost) - 751.0).abs() < 1e-9);
    // One px² in each class.
    for class in [
        &mut cost.opaque_flat,
        &mut cost.blended_plain,
        &mut cost.rounded,
        &mut cost.shadow,
        &mut cost.glyph,
        &mut cost.color_glyph,
        &mut cost.line,
        &mut cost.picture,
        &mut cost.outside_clip,
        &mut cost.hidden,
    ] {
        *class = ClassCost::new(1, 1.0);
    }
    let want = 751.0 + POCO_WEIGHTS.area_weight_sum();
    assert!((modelled_ns(&cost) - want).abs() < 1e-9);
    assert!((POCO_WEIGHTS.area_weight_sum() - 0.83124).abs() < 1e-9);
}
