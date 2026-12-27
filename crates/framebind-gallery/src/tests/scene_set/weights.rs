//! The modelled cost of a frame in ns on the Poco X8 Pro: `Σ area(class) × weight(class) + draws
//! × draw weight`. The weights are the phone's medians from the calibration scenes under replay
//! (`benchmarks/results/android/2026-11-28-poco-weights.md`) and belong to that GPU alone, so
//! they live in these tests and in no framework crate.
//!
//! The classes hold a glass surface as its fallback quad; [`GlassWeights`] is what the glass pass costs on
//! top of that: the medians of five rounds of `scripts/glass-weight.sh` on 2026-12-27, which prints the two
//! numbers. After a new run they go into [`POCO_WEIGHTS`]' field `glass`, and the golden lines are written again.

use framebind_render::cost::{ClassCost, FrameCost, GlassCost};
use framebind_render::renderer_config::{RendererConfig, RendererStage, StageChoice};

use crate::scene_set::{Config, SceneId};

/// Stage 0b with stages 1 and 2 opted out.
pub(super) const COORDINATES: RendererConfig = RendererConfig::new()
    .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
    .with_stage(RendererStage::ClampedClip, StageChoice::Off)
    .with_stage(RendererStage::OpaquePath, StageChoice::Off);

/// Stages 0b and 1 with stage 2 opted out: the clamped set draws each quad whole. It is the
/// drawing before stage 2 became the default, which the gates of stage 2 compare against.
pub(super) const CLAMPED: RendererConfig = RendererConfig::new()
    .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
    .with_stage(RendererStage::ClampedClip, StageChoice::On)
    .with_stage(RendererStage::OpaquePath, StageChoice::Off);

/// Stage 2 with depth, as the backend draws by default on a device that has depth.
pub(super) const OPAQUE: RendererConfig =
    CLAMPED.with_stage(RendererStage::OpaquePath, StageChoice::On);

/// Stage 2 forced to runs, as the backend draws by default on a device without depth.
pub(super) const RUNS: RendererConfig = OPAQUE.with_lab_override(true).with_depth(false);

/// The renderer settings the golden file keeps a modelled cost for, each with the word its
/// `modelled` line's key carries.
pub(super) const MODELLED_STAGES: [(&str, RendererConfig); 4] = [
    ("0b", COORDINATES),
    ("clamp", CLAMPED),
    ("depth", OPAQUE),
    ("runs", RUNS),
];

/// How much a frame may cost more under a stage than under the one before, as a share (design
/// gate B).
pub(super) const RISE_TOLERANCE: f64 = 0.005;

/// How much less `after_ns` is than `before_ns`, in percent; 0 for a scene that costs nothing.
pub(super) fn percent_saved(before_ns: f64, after_ns: f64) -> f64 {
    if before_ns > 0.0 {
        100.0 * (before_ns - after_ns) / before_ns
    } else {
        0.0
    }
}

/// For each scene of the set, in order, the `values` of its frames at `config` in the light
/// theme (the cost is the same in both themes), summed. `place` says which scene, configuration
/// and theme a frame is of.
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

/// What a class of shaded area and a draw cost on one GPU.
pub(super) struct Weights {
    /// Each class's cost, in ns per px².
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
    /// The cost of one draw call, in ns.
    pub(super) draw_ns: f64,
    /// `None` until the glass pass is measured on the GPU: a frame's time then holds none of it, which the
    /// golden file marks `glass=unweighted`.
    pub(super) glass: Option<GlassWeights>,
}

/// What the glass pass costs on one GPU, on top of the fallback quads of its surfaces, in ns per px².
#[derive(Clone, Copy)]
pub(super) struct GlassWeights {
    /// A pixel the pass writes before the frame: of the page, of the half-size backdrop, or of a blur. It
    /// holds what the calibration scene's checker costs on the page: a page of more layers costs more.
    pub(super) pass: f64,
    /// A pixel of a surface composited from its blur, past what its solid fallback costs.
    pub(super) composite: f64,
}

/// The pixels of the page for one of the half-size backdrop shrunk from it.
const PAGE_PER_BACKDROP: f64 = 4.0;

impl GlassWeights {
    /// The modelled GPU time of a frame's glass surfaces past their fallbacks, in ns.
    fn modelled_ns(self, glass: &GlassCost) -> f64 {
        let written = (PAGE_PER_BACKDROP + 1.0) * glass.backdrop_area_px + glass.blur_area_px;
        written * self.pass + glass.composite_area_px * self.composite
    }
}

/// The Poco X8 Pro (Mali-G720) as measured on 2026-11-28.
pub(super) const POCO_WEIGHTS: Weights = Weights {
    opaque_flat: 0.01638,
    blended_plain: 0.06842,
    rounded: 0.07153,
    shadow: 0.28753,
    glyph: 0.03423,
    // No calibration scene draws colour glyphs, and the design counts grey and colour glyphs as
    // one class: the grey weight stands in.
    color_glyph: 0.03423,
    line: 0.17897,
    // No calibration scene draws pictures: a picture's fill is priced as a rounded quad's, whose
    // coverage it runs, until a scene with pictures measures it.
    picture: 0.07153,
    // An upper bound: a fragment outside its clip runs the clip test and discards, which is no
    // more of the shader than a plain quad's fragment runs.
    outside_clip: 0.06842,
    // A lower bound: the depth test rejects a hidden fragment before it is shaded.
    hidden: 0.0,
    draw_ns: 375.5,
    // `scripts/glass-weight.sh` prints the line that goes here.
    glass: Some(GlassWeights {
        pass: 0.414_61,
        composite: 0.281_29,
    }),
};

impl Weights {
    /// The modelled GPU time of one frame's `cost`, in ns.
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

    /// The ns that one px² more in each of the glass pass's three areas costs; 0 with no glass weight.
    pub(super) fn glass_weight_sum(&self) -> f64 {
        let mut glass = GlassCost::new();
        glass.backdrop_area_px = 1.0;
        glass.blur_area_px = 1.0;
        glass.composite_area_px = 1.0;
        self.glass.map_or(0.0, |w| w.modelled_ns(&glass))
    }

    /// The weights of the ten classes, summed: the ns that one px² in every class costs.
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

/// [`Weights::modelled_ns`] with the Poco's weights.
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
    // Forty pixels of the page, ten of the backdrop and six of the blur, then the surface.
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
    // One px² in each class: the ten weights, and the draws on top.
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
