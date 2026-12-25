//! The level plan of the dual Kawase blur: how many levels the blur goes down and back up, and
//! how far apart its taps sit, chosen from the asked sigma; the taps themselves; and how far one
//! output pixel's taps reach.
//!
//! The blur runs on the half-size backdrop. Level 0 is that target, and level `n` halves level
//! `n - 1` (sides rounded up). A plan of `levels` levels runs `levels - 1` passes down (each to
//! the next smaller level, [`DOWN_TAPS`]) and as many back up ([`UP_TAPS`]); a plan of one level
//! runs none. Every tap sits a whole number of half texels from the output pixel's centre mapped
//! into the source, so each bilinear weight is a multiple of 1/4 on each axis and the GPU's
//! filter computes it exactly (`offsets_are_whole_half_texels` tests it).

use crate::clip::PixelRect;
use crate::geometry::Size;

/// The most levels a plan has, the half-size target counted as the first: down to a sixteenth
/// of the surface and back.
pub(crate) const MAX_BLUR_LEVELS: u8 = 4;

/// The narrowest tap offset of a plan, in half texels. One half texel leaves the response
/// visibly non-Gaussian and dependent on where a pixel lies on the deepest level's grid.
pub(crate) const MIN_OFFSET_HALVES: u8 = 2;

/// The widest tap offset of a plan with fewer than [`MAX_BLUR_LEVELS`] levels, in half texels.
/// A wider blur takes one more level instead: each level is a quarter of the pixels of the one
/// above it, and narrow taps keep the response close to a Gaussian.
pub(crate) const MAX_SHALLOW_OFFSET_HALVES: u8 = 4;

/// The widest tap offset of a plan of [`MAX_BLUR_LEVELS`] levels, in half texels. A sigma past
/// that plan's gets that plan: a lighter blur than asked.
pub(crate) const MAX_OFFSET_HALVES: u8 = 8;

/// The smallest sigma at half size, in px, that gets a blur: below it the half-size copy is
/// drawn as it is.
pub(crate) const MIN_BLUR_SIGMA_HALF_PX: f32 = 1.0;

/// How far, in surface px, a half-size texel's own footprint reaches from its centre: the
/// backdrop is drawn at half size, so each texel holds what lies within one surface px of its
/// centre on each axis.
pub(crate) const HALF_TEXEL_FOOTPRINT_PX: f32 = 1.0;

/// How far, in surface px, the composite's bilinear read of the half-size blur reaches from a
/// surface pixel: up to one half-size texel, two surface px.
pub(crate) const COMPOSITE_READ_PX: f32 = 2.0;

/// How the blur goes down and back up: the number of levels and the tap offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LevelPlan {
    /// 1 to [`MAX_BLUR_LEVELS`]; 1 is the half-size copy with no pass.
    levels: u8,
    /// The tap offset in half texels of each pass's source level; 0 with one level.
    offset_halves: u8,
}

/// One tap of a pass: where it sits, in units of the plan's tap offset on each axis, and its
/// weight, out of the pass's [`Pass::weight_sum`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tap {
    pub(crate) x: i8,
    pub(crate) y: i8,
    pub(crate) weight: u8,
}

const fn tap(x: i8, y: i8, weight: u8) -> Tap {
    Tap { x, y, weight }
}

/// The down pass's taps: the centre at 4/8 and the four diagonal corners at 1/8 each.
/// `shaders/blur_down.wgsl` holds the same five.
pub(crate) const DOWN_TAPS: [Tap; 5] = [
    tap(0, 0, 4),
    tap(-1, -1, 1),
    tap(1, -1, 1),
    tap(-1, 1, 1),
    tap(1, 1, 1),
];

/// The up pass's taps: four on the axes at twice the offset, 1/12 each, and four on the
/// diagonals at the offset, 2/12 each. `shaders/blur_up.wgsl` holds the same eight.
pub(crate) const UP_TAPS: [Tap; 8] = [
    tap(-2, 0, 1),
    tap(2, 0, 1),
    tap(0, -2, 1),
    tap(0, 2, 1),
    tap(-1, -1, 2),
    tap(1, -1, 2),
    tap(-1, 1, 2),
    tap(1, 1, 2),
];

/// A pass of the blur: down to the next smaller level, or up to the next larger one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    Down,
    Up,
}

impl Pass {
    /// The taps of the pass.
    pub(crate) fn taps(self) -> &'static [Tap] {
        match self {
            Pass::Down => &DOWN_TAPS,
            Pass::Up => &UP_TAPS,
        }
    }

    /// The sum of the pass's tap weights: the divisor of the weighted sum (8 going down, 12
    /// going up, the divisors the shaders write).
    pub(crate) fn weight_sum(self) -> f32 {
        self.taps().iter().map(|tap| f32::from(tap.weight)).sum()
    }

    /// The position in source texels, along one axis, of the centre of the output pixel at
    /// `out` (a pixel centre of the output level, `i + 0.5`): the output level is half the source
    /// going down and twice it going up. The shaders compute the same from the fragment position.
    pub(crate) fn source_centre(self, out: f32) -> f32 {
        match self {
            Pass::Down => out * 2.0,
            Pass::Up => out * 0.5,
        }
    }

    /// Where an output pixel's centre falls between the source texel edges, as fractions of a
    /// texel: every one going down, and two in turn going up.
    fn phases(self) -> &'static [f32] {
        match self {
            Pass::Down => &[0.0],
            Pass::Up => &[0.25, 0.75],
        }
    }
}

impl LevelPlan {
    /// No blur: the half-size copy as it is.
    pub(crate) const NONE: LevelPlan = LevelPlan {
        levels: 1,
        offset_halves: 0,
    };

    /// The number of levels, the half-size target counted as the first.
    pub(crate) const fn levels(self) -> u8 {
        self.levels
    }

    /// The tap offset in half texels.
    pub(crate) const fn offset_halves(self) -> u8 {
        self.offset_halves
    }

    /// The tap offset in texels of each pass's source level: what the reference and the shaders
    /// multiply each tap's position by.
    pub(crate) fn offset_texels(self) -> f32 {
        f32::from(self.offset_halves) * 0.5
    }

    /// The passes in order: `levels - 1` down, then as many up, each with the level it reads.
    pub(crate) fn passes(self) -> impl Iterator<Item = (Pass, u8)> {
        let deepest = self.levels - 1;
        let down = (0..deepest).map(|level| (Pass::Down, level));
        let up = (1..=deepest).rev().map(|level| (Pass::Up, level));
        down.chain(up)
    }

    /// Every plan [`level_plan`] can choose but [`LevelPlan::NONE`], from the lightest blur to
    /// the heaviest: both their sigmas and their supports rise along it.
    pub(crate) fn every() -> impl Iterator<Item = LevelPlan> {
        (2..=MAX_BLUR_LEVELS).flat_map(|levels| {
            let widest = if levels == MAX_BLUR_LEVELS {
                MAX_OFFSET_HALVES
            } else {
                MAX_SHALLOW_OFFSET_HALVES
            };
            (MIN_OFFSET_HALVES..=widest).map(move |offset_halves| LevelPlan {
                levels,
                offset_halves,
            })
        })
    }

    /// The standard deviation of the plan's response along one axis, in half-size px: each
    /// pass's variance (its taps' spread and the bilinear filter's own, over the pass's phases)
    /// in its source level's texels, scaled to half-size px, summed over the passes. It is the
    /// response's second moment averaged over where a pixel lies on the deepest level's grid.
    pub(crate) fn sigma_half_px(self) -> f32 {
        let offset = self.offset_texels();
        let variance: f32 = self
            .passes()
            .map(|(pass, source)| pass_variance(pass, offset) * texel_half_px(source).powi(2))
            .sum();
        variance.sqrt()
    }
}

/// The side of a texel of `level` in half-size px.
fn texel_half_px(level: u8) -> f32 {
    f32::from(1u16 << level)
}

/// The fraction of a texel from the centre below `position` (source texels) to `position`: the
/// weight of the texel above it in a bilinear read.
fn bilinear_fraction(position: f32) -> f32 {
    (position - 0.5).rem_euclid(1.0)
}

/// One pass's variance along one axis, in source texels squared, averaged over its phases.
fn pass_variance(pass: Pass, offset: f32) -> f32 {
    let phases = pass.phases();
    let mut total = 0.0;
    for &phase in phases {
        for tap in pass.taps() {
            let x = f32::from(tap.x) * offset;
            let fraction = bilinear_fraction(phase + x);
            let bilinear = fraction * (1.0 - fraction);
            total += f32::from(tap.weight) * (x * x + bilinear);
        }
    }
    total / (pass.weight_sum() * phases.len() as f32)
}

/// How far one pass reaches along one axis, in source texels: from the output pixel's centre to
/// the farthest source texel centre with a weight that is not zero, over every tap and phase.
/// A bilinear read at `p` weighs the centres less than one texel from `p`.
fn pass_reach_texels(pass: Pass, offset: f32) -> f32 {
    let mut reach: f32 = 0.0;
    for &phase in pass.phases() {
        for tap in pass.taps() {
            let at = phase + f32::from(tap.x) * offset;
            let farthest_centre = (at + 0.5).ceil() - 0.5;
            reach = reach.max(farthest_centre - phase);
        }
    }
    reach
}

/// The plan for a blur of `sigma_half_px` (the sigma at half size, in px): the plan of
/// [`LevelPlan::every`] whose sigma is nearest, as a ratio. A sigma below
/// [`MIN_BLUR_SIGMA_HALF_PX`], negative, NaN or infinite is no blur ([`LevelPlan::NONE`]).
///
/// How near: at the glass tiers' sigmas (12, 22 and 28 dp at 2x and 3x) within 10%; between two
/// plans, whose sigmas lie up to about 1.43 apart, within about 19.7% (just past their geometric
/// middle, near 3.1, 7.0 and 14.3); below the lightest plan's sigma (2.61) more, up to 2.61
/// times at [`MIN_BLUR_SIGMA_HALF_PX`]; above the heaviest plan's (44.51) the blur is lighter than
/// asked.
pub(crate) fn level_plan(sigma_half_px: f32) -> LevelPlan {
    if !sigma_half_px.is_finite() || sigma_half_px < MIN_BLUR_SIGMA_HALF_PX {
        return LevelPlan::NONE;
    }
    let distance = |plan: LevelPlan| (plan.sigma_half_px() / sigma_half_px).ln().abs();
    let mut best = LevelPlan::NONE;
    let mut best_distance = f32::INFINITY;
    for plan in LevelPlan::every() {
        // Strictly nearer only: of two plans as near, the lighter one stays.
        let d = distance(plan);
        if d < best_distance {
            best = plan;
            best_distance = d;
        }
    }
    best
}

/// How far one output pixel's taps reach, in surface px, summed over the passes: the farthest
/// half-size pixel centre whose value reaches an output pixel centre, on either axis, doubled
/// from half-size px to surface px. 0 for [`LevelPlan::NONE`].
pub(crate) fn support_px(plan: LevelPlan) -> f32 {
    let offset = plan.offset_texels();
    let half_px: f32 = plan
        .passes()
        .map(|(pass, source)| pass_reach_texels(pass, offset) * texel_half_px(source))
        .sum();
    half_px * 2.0
}

/// How far, in surface px, anything drawn under a glass surface can reach a pixel of it: the
/// half-size texel's footprint ([`HALF_TEXEL_FOOTPRINT_PX`]), the blur's taps ([`support_px`])
/// and the composite's read ([`COMPOSITE_READ_PX`]). A pixel of the surface depends on nothing
/// farther than this, on either axis, from the place it reads (its own, or the lens's), so content
/// past the places read grown by it
/// never shows through the glass. 3 for [`LevelPlan::NONE`].
pub(crate) fn reach_px(plan: LevelPlan) -> f32 {
    HALF_TEXEL_FOOTPRINT_PX + support_px(plan) + COMPOSITE_READ_PX
}

/// The size of `level` of a blur whose half-size target is `half`: each level halves the one
/// above it, sides rounded up.
pub(crate) fn level_size(half: Size, level: u8) -> Size {
    let shrink = |side: u32| side.div_ceil(1 << level);
    Size {
        w: shrink(half.w),
        h: shrink(half.h),
    }
}

/// A region of the half-size target on `level`: its corner and its size halved as the level's are,
/// the size rounded up. The glass plan places a region at a multiple of the deepest level's texel
/// (`ALIGN_PX`), so the corner is whole on every level and no two regions share a texel. A pass
/// writes it and clamps its taps to the source level's.
pub(crate) fn level_region(region: PixelRect, level: u8) -> PixelRect {
    let size = level_size(
        Size {
            w: region.w,
            h: region.h,
        },
        level,
    );
    PixelRect {
        x: region.x >> level,
        y: region.y >> level,
        w: size.w,
        h: size.h,
    }
}
