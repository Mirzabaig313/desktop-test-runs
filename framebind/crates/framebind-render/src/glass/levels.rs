//! The blur ladder: the blurs a glass surface can read its backdrop at, how each is made from the
//! half-size backdrop, and how far each reaches.
//!
//! The backdrop is drawn once, at the surface's size, and shrunk to half of it: level 0. Each pass down
//! writes the next level, half the size of the one above it ([`DOWN_TAPS`]), and one pass up from a
//! level writes a smooth blur a level above it ([`UP_TAPS`]). That is the dual Kawase blur, cut short: a blur is read from the
//! small level it is smooth on, through the sampler's filter, and never brought back up to half size.
//!
//! **The rungs.** Rung 0 is level 0 as it is. Rung `r` is written up from level `r` as its
//! pass down left it: into level `r - 1`, or for rung 1 into a texture of its own, since level 0 is
//! read too. The passes up run from rung 1 on, so each reads its level before the next one
//! overwrites it, and only the rungs a surface reads are written ([`rungs_read`]). Each rung blurs
//! twice as wide as the one under it ([`RUNG_SIGMA_PX`]).
//!
//! **A read of any sigma** ([`ladder_place`]) lies between two rungs and mixes them, by the share that
//! gives the asked variance. So the glass changes with no step when a slider or a surface's size moves
//! a sigma. A sigma of up to [`COPY_SIGMA_PX`] is rung 0 alone, whose own pixel and filter blur by
//! about 1 px: Apple's sharp read of 0.5 dp is nearer to it than to a full-size copy blurred by 1 px.
//!
//! Every tap sits a whole number of texels from the output pixel's centre mapped into the source, so
//! each bilinear weight is a multiple of 1/4 on each axis and the GPU's filter computes it exactly
//! (`taps_weigh_in_quarters` tests it).

#[cfg(any(test, feature = "glass"))]
use crate::clip::PixelRect;
#[cfg(any(test, feature = "glass"))]
use crate::geometry::Size;

/// The deepest level the passes go down to: a sixty-fourth of the half-size backdrop. The widest read
/// of the Glass look, 34 dp, is 102 px on a screen of 3 px a dp.
pub(crate) const DEEPEST_LEVEL: u8 = 6;

/// The rungs of the ladder, rung 0 (level 0 as it is) among them.
pub(crate) const RUNGS: usize = DEEPEST_LEVEL as usize + 1;

/// The largest sigma, in surface px, that rung 0 alone is read for.
pub(crate) const COPY_SIGMA_PX: f32 = 2.0;

/// The sigma of each rung in surface px: the passes' own (`rungs_blur_by_their_sigma` tests it).
/// Rung 0's place holds [`COPY_SIGMA_PX`], from which the first mix starts.
pub(crate) const RUNG_SIGMA_PX: [f32; RUNGS] = [
    COPY_SIGMA_PX,
    5.228,
    10.599,
    21.268,
    42.572,
    85.161,
    170.330,
];

/// How many sigmas of a read its reach holds, where the passes' own taps reach farther. Every tap
/// is held inside the surface's place, which is its reach, so what lies past it changes no pixel; the
/// texels at the place's edge stand in for it. They stand for a hundredth or two of the weight, at the
/// glass's own edge: at most 4 levels of 255, where white begins at the reach's end over black. A longer
/// reach draws more under every surface, and turns glass solid for a secret farther away.
pub(crate) const REACH_SIGMAS: f32 = 2.5;

/// How far, in surface px, a half-size texel's own footprint reaches from its centre: it is the mean of
/// the two by two surface pixels it covers.
pub(crate) const HALF_TEXEL_FOOTPRINT_PX: f32 = 1.0;

/// One tap of a pass: where it sits, in source texels from the output pixel's centre, and its
/// weight, out of the pass's [`Pass::weight_sum`].
#[derive(Clone, Copy, Debug)]
#[cfg_attr(
    not(any(test, feature = "glass")),
    expect(
        dead_code,
        reason = "a build with no glass pass reads how far a tap lies, not its weight"
    )
)]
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

/// The up pass's taps: four on the axes two texels away, 1/12 each, and four on the diagonals one
/// texel away, 2/12 each. `shaders/blur_up.wgsl` holds the same eight.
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

/// A pass of the blur: down to the next smaller level, or up to a rung of the next larger size.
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
    #[cfg(any(test, feature = "glass"))]
    pub(crate) fn weight_sum(self) -> f32 {
        self.taps().iter().map(|tap| f32::from(tap.weight)).sum()
    }

    /// The position in source texels, along one axis, of the centre of the output pixel at
    /// `out` (a pixel centre of the output, `i + 0.5`): the output is half the source going down
    /// and twice it going up. The shaders compute the same from the fragment position.
    #[cfg(any(test, feature = "glass"))]
    pub(crate) fn source_centre(self, out: f32) -> f32 {
        match self {
            Pass::Down => out * 2.0,
            Pass::Up => out * 0.5,
        }
    }

    /// Where an output pixel's centre falls between the source texel edges, as fractions of a
    /// texel: every one going down, and two in turn going up.
    pub(crate) fn phases(self) -> &'static [f32] {
        match self {
            Pass::Down => &[0.0],
            Pass::Up => &[0.25, 0.75],
        }
    }
}

/// How far one pass reaches along one axis, in source texels: from the output pixel's centre to
/// the farthest source texel centre with a weight that is not zero, over every tap and phase.
/// A bilinear read at `p` weighs the centres less than one texel from `p`.
fn pass_reach_texels(pass: Pass) -> f32 {
    let mut reach: f32 = 0.0;
    for &phase in pass.phases() {
        for tap in pass.taps() {
            let at = phase + f32::from(tap.x);
            let farthest_centre = (at + 0.5).ceil() - 0.5;
            reach = reach.max(farthest_centre - phase);
        }
    }
    reach
}

/// The side of a texel of `level` in surface px.
fn texel_px(level: u8) -> f32 {
    f32::from(2u16 << level)
}

/// The level whose size rung `rung` has: rung 1 is half size, as rung 0 is.
pub(crate) fn rung_level(rung: u8) -> u8 {
    rung.saturating_sub(1)
}

/// How far, in surface px, anything drawn can reach a pixel that reads rung `rung`: the half-size
/// texel's footprint, the passes' taps, and the composite's bilinear read, one texel of the rung.
pub(crate) fn rung_reach_px(rung: u8) -> f32 {
    let down: f32 = (0..rung).map(texel_px).sum();
    let up = if rung > 0 { texel_px(rung) } else { 0.0 };
    HALF_TEXEL_FOOTPRINT_PX
        + pass_reach_texels(Pass::Down) * down
        + pass_reach_texels(Pass::Up) * up
        + texel_px(rung_level(rung))
}

/// Where a read of `sigma_px` lies on the ladder: a rung, or between two, the fraction the upper
/// one's share. The share gives the asked variance: the two rungs' variances mix as the rungs do.
/// Negative, NaN and at most [`COPY_SIGMA_PX`] is rung 0; past the last rung's sigma, the last: a
/// lighter blur than asked.
pub(crate) fn ladder_place(sigma_px: f32) -> f32 {
    let variance = |rung: usize| RUNG_SIGMA_PX[rung] * RUNG_SIGMA_PX[rung];
    if sigma_px.is_nan() || sigma_px <= COPY_SIGMA_PX {
        return 0.0;
    }
    let Some(upper) = RUNG_SIGMA_PX.iter().position(|&s| sigma_px <= s) else {
        return f32::from(DEEPEST_LEVEL);
    };
    let lower = upper - 1;
    let share = (sigma_px * sigma_px - variance(lower)) / (variance(upper) - variance(lower));
    lower as f32 + share
}

/// The rungs a read at `place` mixes, as bits: the one at or under it and, between two, the one over
/// it.
pub(crate) fn rungs_read(place: f32) -> u8 {
    let lower = 1u8 << place as u8;
    if place.fract() > 0.0 {
        lower | (lower << 1)
    } else {
        lower
    }
}

/// How far, in whole surface px, anything drawn can reach a pixel that reads the backdrop at
/// `sigma_px`: as far as the taps of its highest rung do, and at most [`REACH_SIGMAS`] of the
/// sigma, to which the surface's place holds them. Never under rung 0's.
pub(crate) fn read_reach_px(sigma_px: f32) -> f32 {
    let rungs = rungs_read(ladder_place(sigma_px));
    let taps = rung_reach_px(7 - rungs.leading_zeros() as u8);
    let held = (REACH_SIGMAS * sigma_px).ceil();
    if held < taps {
        held.max(rung_reach_px(0))
    } else {
        taps
    }
}

/// The deepest level the passes go down to for a surface that reads `rungs`: rung `r` is written up
/// from level `r`.
pub(crate) fn deepest_level(rungs: u8) -> u8 {
    debug_assert!(rungs != 0, "a surface reads a rung");
    7 - rungs.leading_zeros() as u8
}

/// The least side, in half-size texels, of a place on which reads of `rungs` show the surface's own texels
/// alone: more than half a texel of the smallest level read. A read between two rungs is held half a texel
/// of the smaller level inside the place (`inside_place` of glass.wgsl), and on a shorter side that lies
/// past the finer level's one texel. 1 where only rungs of half size are read.
#[cfg(any(test, feature = "glass"))]
pub(crate) fn least_place_side(rungs: u8) -> u32 {
    (1 << rung_level(deepest_level(rungs))) / 2 + 1
}

/// The size of `level` of a blur whose half-size target is `half`: each level halves the one
/// above it, sides rounded up.
#[cfg(any(test, feature = "glass"))]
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
#[cfg(any(test, feature = "glass"))]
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
