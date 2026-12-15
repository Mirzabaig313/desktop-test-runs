//! The CPU depth buffer of the opaque path's depth mode: a 16-bit unsigned normalised
//! attachment, cleared to 1.0, tested LESS.
//!
//! Pass A (the interiors, front to back) tests and writes; pass B (everything else, in paint
//! order) tests and writes nothing. A depth is converted to the attachment as
//! `convertFloatToUint(depth * 65,535)`, which Vulkan lets round to either of the two nearest
//! integers: [`DepthRounding`] models the usual rule (to nearest) and the two ways to round every
//! value alike, floor and ceil, so a test can show the order does not depend on the choice.

use super::Size;

/// The steps of the attachment: the depth 1.0, which is also the clear value.
const D16_STEPS: f64 = 65_535.0;

/// How a float depth becomes one of the attachment's steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DepthRounding {
    /// To the nearest step: the usual rule.
    Nearest,
    /// Down. Vulkan allows either neighbour, and a rule that rounds every value one way is
    /// floor or ceil.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only the tests show the order holds under floor")
    )]
    Floor,
    /// Up.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only the tests show the order holds under ceil")
    )]
    Ceil,
}

/// A depth attachment over the surface, and the state of the pass drawing into it.
pub(super) struct DepthTest {
    width: u32,
    /// The stored step of each pixel, row by row.
    steps: Vec<u16>,
    rounding: DepthRounding,
    /// The step of the primitive being drawn; `None` before the first primitive.
    primitive: Option<u16>,
    /// Pass A stores the depth of a passing write; pass B stores nothing.
    stores: bool,
    /// Pass B writes the test rejected: the writes the interiors hide.
    hidden: u64,
    /// Pass B writes the test passed: what a precise occlusion query around pass B counts.
    passed: u64,
    /// Pass A writes that passed over a pixel an earlier pass A write had stored; only the
    /// tests read it.
    #[cfg(test)]
    overwrites: u64,
}

impl DepthTest {
    /// An attachment of `surface`, cleared to 1.0, in pass A.
    pub(super) fn new(surface: Size, rounding: DepthRounding) -> Self {
        Self {
            width: surface.w,
            steps: vec![clear_step(); surface.w as usize * surface.h as usize],
            rounding,
            primitive: None,
            stores: true,
            hidden: 0,
            passed: 0,
            #[cfg(test)]
            overwrites: 0,
        }
    }

    /// Pass A: a passing write stores its depth.
    pub(super) fn begin_pass_a(&mut self) {
        self.stores = true;
    }

    /// Pass B: the test stays, and no write stores its depth.
    pub(super) fn begin_pass_b(&mut self) {
        self.stores = false;
    }

    /// The step the attachment stores for `depth`.
    fn step_of(&self, depth: f32) -> u16 {
        let scaled = f64::from(depth) * D16_STEPS;
        let rounded = match self.rounding {
            DepthRounding::Nearest => scaled.round(),
            DepthRounding::Floor => scaled.floor(),
            DepthRounding::Ceil => scaled.ceil(),
        };
        rounded.clamp(0.0, D16_STEPS) as u16
    }

    /// The writes that follow are of a primitive with depth `depth`.
    pub(super) fn set_depth(&mut self, depth: f32) {
        self.primitive = Some(self.step_of(depth));
    }

    /// Whether the write at `(x, y)` passes the test LESS against the stored step, storing its
    /// depth in pass A. Pass B counts every write it tests, as hidden when it fails and as passed
    /// when it passes.
    ///
    /// # Panics
    ///
    /// Before the first [`DepthTest::set_depth`]: a write in depth mode always has a primitive.
    pub(super) fn admits(&mut self, x: u32, y: u32) -> bool {
        let depth = self
            .primitive
            .expect("a write in depth mode follows set_depth");
        let stored = &mut self.steps[y as usize * self.width as usize + x as usize];
        if depth >= *stored {
            self.hidden += u64::from(!self.stores);
            return false;
        }
        self.passed += u64::from(!self.stores);
        if self.stores {
            #[cfg(test)]
            {
                self.overwrites += u64::from(*stored != clear_step());
            }
            *stored = depth;
        }
        true
    }

    /// The pass B writes the test rejected.
    pub(super) fn hidden(&self) -> u64 {
        self.hidden
    }

    /// The pass B writes the test passed.
    pub(super) fn passed(&self) -> u64 {
        self.passed
    }

    /// The pass A writes that passed over an earlier pass A write: zero when the interiors are
    /// drawn front to back, since the nearest one comes first and the rest fail.
    #[cfg(test)]
    pub(super) fn overwrites(&self) -> u64 {
        self.overwrites
    }
}

/// The step of the clear value 1.0.
fn clear_step() -> u16 {
    D16_STEPS as u16
}
