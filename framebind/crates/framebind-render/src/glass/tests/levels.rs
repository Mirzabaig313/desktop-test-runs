//! The blur ladder: how a sigma becomes a place on it, what each rung blurs by, and how far a read
//! reaches.

use super::super::levels::{
    COPY_SIGMA_PX, DEEPEST_LEVEL, Pass, REACH_SIGMAS, RUNG_SIGMA_PX, RUNGS, deepest_level,
    ladder_place, read_reach_px, rung_level, rung_reach_px, rungs_read,
};
use crate::geometry::Size;
use crate::testing::reference::glass::{Rounding, Texels, composite_read, half_size_read, rung_of};

#[test]
fn taps_weigh_in_quarters() {
    for pass in [Pass::Down, Pass::Up] {
        // Every output pixel of the pass: two neighbours give both phases of an up pass.
        for out in [0.5_f32, 1.5, 2.5] {
            let centre = pass.source_centre(out);
            for tap in pass.taps() {
                for at in [centre + f32::from(tap.x), centre + f32::from(tap.y)] {
                    // Where a bilinear read at `at` sits between two texel centres.
                    let fraction = (at - 0.5).rem_euclid(1.0);
                    let quarters = fraction * 4.0;
                    assert_eq!(quarters.fract(), 0.0, "{pass:?}: a tap at {at}");
                }
            }
        }
    }
}

#[test]
fn ladder_rises_with_no_step() {
    // From rung 0 to past the last, in steps of a hundredth of a px: never down, and never by more
    // than a sigma that small can ask for.
    let mut last = ladder_place(0.0);
    assert_eq!(last, 0.0);
    for step in 1..=18_000 {
        let place = ladder_place(step as f32 * 0.01);
        assert!(place >= last, "{step}: {place} after {last}");
        assert!(place - last < 0.005, "{step}: {place} after {last}");
        last = place;
    }
    assert_eq!(last, f32::from(DEEPEST_LEVEL), "past the last rung's sigma");
}

#[test]
fn ladder_holds_each_rung_at_its_sigma() {
    for (rung, sigma) in RUNG_SIGMA_PX.into_iter().enumerate() {
        assert_eq!(ladder_place(sigma), rung as f32);
    }
    // Between two rungs the mix has the asked variance.
    for pair in RUNG_SIGMA_PX.windows(2) {
        let asked = (pair[0] + pair[1]) / 2.0;
        let share = ladder_place(asked).fract();
        let mixed = (1.0 - share) * pair[0].powi(2) + share * pair[1].powi(2);
        assert!((mixed.sqrt() - asked).abs() < 0.01, "{asked}: {mixed}");
    }
}

#[test]
fn hostile_sigma_stays_on_the_ladder() {
    let none = [
        f32::NAN,
        -f32::NAN,
        f32::NEG_INFINITY,
        -1.0,
        0.0,
        COPY_SIGMA_PX,
    ];
    for sigma in none {
        assert_eq!(ladder_place(sigma), 0.0, "{sigma}");
        assert_eq!(read_reach_px(sigma), rung_reach_px(0), "{sigma}");
    }
    for sigma in [f32::INFINITY, f32::MAX, 1.0e9] {
        assert_eq!(ladder_place(sigma), f32::from(DEEPEST_LEVEL), "{sigma}");
        assert_eq!(read_reach_px(sigma), rung_reach_px(DEEPEST_LEVEL));
    }
}

#[test]
fn a_read_names_the_rungs_it_mixes() {
    assert_eq!(rungs_read(0.0), 0b1);
    assert_eq!(rungs_read(2.0), 0b100);
    assert_eq!(rungs_read(2.5), 0b1100);
    assert_eq!(rungs_read(f32::from(DEEPEST_LEVEL)), 0b100_0000);
    assert_eq!(deepest_level(0b1), 0);
    assert_eq!(deepest_level(0b1101), 3);
    assert_eq!([0, 1, 2, 6].map(rung_level), [0, 0, 1, 5]);
}

/// The unrounded response of rung `rung`, at surface size, to one surface pixel of 1 at `(at, at)`:
/// shrunk to half size (each texel the mean of its four pixels), blurred, and read back by the
/// composite's bilinear read.
fn surface_response(rung: u8, side: u32, at: u32) -> Texels {
    let mut surface = Texels::zeroed(side, side);
    surface.set(at, at, [1.0; 4]);
    let blurred = rung_of(&half_size_read(&surface), rung, Rounding::Never);
    composite_read(&blurred, rung_level(rung), Size { w: side, h: side })
}

/// A side and the places of an impulse that meet every phase of rung `rung`'s passes, on both axes at
/// once, with its whole response inside: one texel of the deepest level it goes down to spans that many
/// surface px.
fn phases(rung: u8) -> (u32, std::ops::Range<u32>) {
    let period = 2 << rung;
    let reach = rung_reach_px(rung) as u32;
    let side = (2 * (reach + 2 * period)).next_multiple_of(period);
    let start = (reach + period).next_multiple_of(period);
    (side, start..start + period)
}

#[test]
fn rungs_blur_by_their_sigma() {
    // The mean spread of a rung's response over its phases, less that of the shrink (two by two
    // pixels) and of the composite's read (a texel's tent), is the passes' own. The deeper rungs
    // are the same passes once more each, and slow in a debug build.
    for rung in 1..=3 {
        let (side, phases) = phases(rung);
        let count = phases.len() as f64;
        let mut variance = 0.0;
        for at in phases {
            let response = surface_response(rung, side, at);
            let (mut weight, mut moment) = (0.0, 0.0);
            for y in 0..side {
                for x in 0..side {
                    let v = f64::from(response.texel(x, y)[0]);
                    weight += v;
                    moment += v * (f64::from(x) - f64::from(at)).powi(2);
                }
            }
            variance += moment / weight / count;
        }
        let texel = f64::from(2u16 << rung_level(rung));
        let own = variance - 0.25 - texel * texel / 6.0;
        let want = f64::from(RUNG_SIGMA_PX[usize::from(rung)]);
        let error = own.sqrt() / want - 1.0;
        assert!(error.abs() < 0.02, "rung {rung}: {} for {want}", own.sqrt());
    }
    // Each rung blurs twice as wide as the one under it, or near it.
    for pair in RUNG_SIGMA_PX[1..].windows(2) {
        assert!((pair[1] / pair[0] - 2.0).abs() < 0.03, "{pair:?}");
    }
    assert_eq!(RUNG_SIGMA_PX.len(), RUNGS);
}

#[test]
fn rung_reach_holds_its_response() {
    // The deeper rungs' images are large in a debug build; their reach is the same sum, a level further
    // each.
    for rung in 0..=3 {
        let reach = rung_reach_px(rung);
        assert_eq!(reach.fract(), 0.0, "rung {rung}: {reach}");
        let (side, phases) = phases(rung);
        let mut farthest = 0;
        for at in phases {
            let response = surface_response(rung, side, at);
            for i in 0..side * side {
                let (x, y) = (i % side, i / side);
                if response.texel(x, y)[0] != 0.0 {
                    farthest = farthest.max(x.abs_diff(at)).max(y.abs_diff(at));
                }
            }
        }
        assert!(farthest as f32 <= reach, "rung {rung}: {farthest} px away");
        // It is not loose: a pixel or two more than the farthest one found.
        assert!(farthest as f32 >= reach - 2.0, "rung {rung}: {farthest}");
    }
}

#[test]
fn a_read_reaches_its_sigmas_at_most() {
    let mut last = 0.0;
    for step in 0..=1_800 {
        let sigma = step as f32 * 0.1;
        let reach = read_reach_px(sigma);
        let taps = rung_reach_px(rungs_read(ladder_place(sigma)).ilog2() as u8);
        let held = (REACH_SIGMAS * sigma).ceil().max(rung_reach_px(0));
        assert_eq!(reach, taps.min(held), "{sigma}");
        assert_eq!(reach.fract(), 0.0, "{sigma}: {reach}");
        assert!(reach >= last, "{sigma}: {reach} after {last}");
        last = reach;
    }
}
