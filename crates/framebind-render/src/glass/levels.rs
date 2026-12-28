//! The blur ladder: how the blurs of a glass backdrop are made, and how far each one reaches.
//!
//! Level 0 is the backdrop at half size. Each pass down writes a level half the size of the last,
//! and one pass up from level `r` writes rung `r`, one level higher. This is the dual Kawase blur,
//! except that a rung is not brought back to half size: the sampler's filter scales it. Rung 0 is
//! level 0 itself. Rung 1 has a texture of its own, since level 0 is also read.
//!
//! A read of any other sigma mixes two neighbouring rungs ([`ladder_place`]), so glass changes
//! without a step.
//!
//! Every tap lies at a multiple of a quarter texel, where the GPU's bilinear filter is exact.

#[cfg(any(test, feature = "glass"))]
use crate::clip::PixelRect;
#[cfg(any(test, feature = "glass"))]
use crate::geometry::Size;

/// The widest read, 34 dp, is 102 px at 3 px per dp, between rungs 5 and 6.
pub(crate) const DEEPEST_LEVEL: u8 = 6;

/// The number of rungs, rung 0 included.
pub(crate) const RUNGS: usize = DEEPEST_LEVEL as usize + 1;

/// Up to this sigma, in surface px, only rung 0 is read.
pub(crate) const COPY_SIGMA_PX: f32 = 2.0;

/// The sigma of each rung, in surface px. Follows from the taps (`rungs_blur_by_their_sigma`).
pub(crate) const RUNG_SIGMA_PX: [f32; RUNGS] = [
    COPY_SIGMA_PX,
    5.228,
    10.599,
    21.268,
    42.572,
    85.161,
    170.330,
];

/// A read reaches at most this many sigmas. The taps are clamped there, which changes the glass by
/// at most 4 levels of 255. A longer reach would draw more under every surface.
pub(crate) const REACH_SIGMAS: f32 = 2.5;

/// Half the side of a half-size texel, in surface px.
pub(crate) const HALF_TEXEL_FOOTPRINT_PX: f32 = 1.0;

/// One tap: its place in source texels from the output pixel's centre, and its weight.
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

/// Also in `shaders/blur_down.wgsl`.
pub(crate) const DOWN_TAPS: [Tap; 5] = [
    tap(0, 0, 4),
    tap(-1, -1, 1),
    tap(1, -1, 1),
    tap(-1, 1, 1),
    tap(1, 1, 1),
];

/// Also in `shaders/blur_up.wgsl`.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    Down,
    Up,
}

impl Pass {
    pub(crate) fn taps(self) -> &'static [Tap] {
        match self {
            Pass::Down => &DOWN_TAPS,
            Pass::Up => &UP_TAPS,
        }
    }

    /// The divisor of the weighted sum.
    #[cfg(any(test, feature = "glass"))]
    pub(crate) fn weight_sum(self) -> f32 {
        self.taps().iter().map(|tap| f32::from(tap.weight)).sum()
    }

    /// Where the output position `out` lies in source texels, on one axis. The shaders do the same.
    #[cfg(any(test, feature = "glass"))]
    pub(crate) fn source_centre(self, out: f32) -> f32 {
        match self {
            Pass::Down => out * 2.0,
            Pass::Up => out * 0.5,
        }
    }

    /// Where output centres fall between two source texel edges, in fractions of a texel.
    pub(crate) fn phases(self) -> &'static [f32] {
        match self {
            Pass::Down => &[0.0],
            Pass::Up => &[0.25, 0.75],
        }
    }
}

/// How far one pass reaches on one axis, in source texels, to the farthest centre with a weight. A
/// bilinear read at `p` weighs the centres less than one texel from `p`.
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

/// The side of a texel of `level`, in surface px.
fn texel_px(level: u8) -> f32 {
    f32::from(2u16 << level)
}

/// The level whose size `rung` has. Rung 1 is half size, like rung 0.
pub(crate) fn rung_level(rung: u8) -> u8 {
    rung.saturating_sub(1)
}

/// How far a change can reach a pixel that reads `rung`, in surface px: through the half-size
/// texel, the passes and the final bilinear read.
pub(crate) fn rung_reach_px(rung: u8) -> f32 {
    let down: f32 = (0..rung).map(texel_px).sum();
    let up = if rung > 0 { texel_px(rung) } else { 0.0 };
    HALF_TEXEL_FOOTPRINT_PX
        + pass_reach_texels(Pass::Down) * down
        + pass_reach_texels(Pass::Up) * up
        + texel_px(rung_level(rung))
}

/// Where a read of `sigma_px` lies on the ladder. The whole part is the lower rung and the fraction
/// is the share of the upper one, chosen so that the variances mix to the one asked for. NaN gives
/// rung 0, and anything past the last rung gives the last.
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

/// The one or two rungs that a read at `place` mixes, as bits.
pub(crate) fn rungs_read(place: f32) -> u8 {
    let lower = 1u8 << place as u8;
    if place.fract() > 0.0 {
        lower | (lower << 1)
    } else {
        lower
    }
}

/// How far a change can reach a pixel that reads at `sigma_px`, in surface px.
pub(crate) fn read_reach_px(sigma_px: f32) -> f32 {
    let rungs = rungs_read(ladder_place(sigma_px));
    let taps = rung_reach_px(deepest_level(rungs));
    let held = (REACH_SIGMAS * sigma_px).ceil();
    if held < taps {
        held.max(rung_reach_px(0))
    } else {
        taps
    }
}

/// The deepest level needed for `rungs`, since rung `r` is written from level `r`.
pub(crate) fn deepest_level(rungs: u8) -> u8 {
    debug_assert!(rungs != 0, "a surface reads a rung");
    7 - rungs.leading_zeros() as u8
}

/// The smallest region, in half-size texels per side, on which `rungs` can be read. `glass.wgsl`
/// keeps a mixed read half a texel of the smaller level inside the region (`inside_place`). On a
/// smaller region that point would lie outside the finer level's only texel.
#[cfg(any(test, feature = "glass"))]
pub(crate) fn least_place_side(rungs: u8) -> u32 {
    (1 << rung_level(deepest_level(rungs))) / 2 + 1
}

/// The size of `level`, rounded up, when level 0 has the size `half`.
#[cfg(any(test, feature = "glass"))]
pub(crate) fn level_size(half: Size, level: u8) -> Size {
    let shrink = |side: u32| side.div_ceil(1 << level);
    Size {
        w: shrink(half.w),
        h: shrink(half.h),
    }
}

/// A region of level 0 on `level`. The corner stays whole, because regions start at multiples of
/// the deepest level's texel.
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
