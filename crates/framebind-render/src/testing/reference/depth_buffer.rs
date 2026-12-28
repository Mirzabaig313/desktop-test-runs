//! The depth buffer of the opaque path: 16-bit unsigned normalised, cleared to 1.0, tested LESS.
//!
//! Vulkan lets a depth round to either of the two nearest steps. The tests draw with each
//! [`DepthRounding`] to show that the order does not depend on it.

use super::Size;

/// The step of depth 1.0, the clear value.
const D16_STEPS: f64 = 65_535.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DepthRounding {
    Nearest,
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only the tests show the order holds under floor")
    )]
    Floor,
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only the tests show the order holds under ceil")
    )]
    Ceil,
}

pub(super) struct DepthTest {
    width: u32,
    /// The stored step of each pixel, row by row.
    steps: Vec<u16>,
    rounding: DepthRounding,
    /// The step of the primitive being drawn.
    primitive: Option<u16>,
    /// Pass A stores the depth of a passing write, pass B does not.
    stores: bool,
    /// Pass B writes that the test rejected.
    hidden: u64,
    /// Pass B writes that passed the test.
    passed: u64,
    /// Pass A writes over a pixel that pass A had written.
    #[cfg(test)]
    overwrites: u64,
}

impl DepthTest {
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

    pub(super) fn begin_pass_a(&mut self) {
        self.stores = true;
    }

    pub(super) fn begin_pass_b(&mut self) {
        self.stores = false;
    }

    fn step_of(&self, depth: f32) -> u16 {
        let scaled = f64::from(depth) * D16_STEPS;
        let rounded = match self.rounding {
            DepthRounding::Nearest => scaled.round(),
            DepthRounding::Floor => scaled.floor(),
            DepthRounding::Ceil => scaled.ceil(),
        };
        rounded.clamp(0.0, D16_STEPS) as u16
    }

    pub(super) fn set_depth(&mut self, depth: f32) {
        self.primitive = Some(self.step_of(depth));
    }

    /// Whether the write at `(x, y)` passes the test. Pass A stores its depth, and pass B counts
    /// it.
    ///
    /// # Panics
    ///
    /// Before the first [`DepthTest::set_depth`].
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

    pub(super) fn hidden(&self) -> u64 {
        self.hidden
    }

    pub(super) fn passed(&self) -> u64 {
        self.passed
    }

    #[cfg(test)]
    pub(super) fn overwrites(&self) -> u64 {
        self.overwrites
    }
}

fn clear_step() -> u16 {
    D16_STEPS as u16
}
