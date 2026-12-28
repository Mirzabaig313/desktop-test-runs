//! Chooses the window's scale and sizes its buffer.
//!
//! The first of these that is known applies: the scale of `wp_fractional_scale_v1`, then
//! `wl_surface.preferred_buffer_scale`, then the largest scale of the outputs the surface is on.
//! The first configure comes before the surface is on any output, so until then the largest scale
//! of all outputs is the guess.
//!
//! Every scale goes through `wp_viewport`, and the surface's own buffer scale stays 1. With another
//! buffer scale, a buffer whose sides are not a multiple of it is a fatal protocol error, and an
//! old buffer can still be committed after a scale change. Without `wp_viewporter` the window stays
//! at 1.
//!
//! Scales outside the limits are refused, and the last good one stays.

use framebind_host::driver::{Configure, UNSCALED};
use framebind_host::host::viewport::viewport_from_window;

use crate::wayland::input::Batch;
use crate::wayland::outputs::{MAX_OUTPUTS, Outputs, integer_scale};

#[cfg(test)]
mod tests;

/// `wp_fractional_scale_v1` counts in 120ths.
pub(crate) const SCALE_DENOMINATOR: u32 = 120;

/// 0.25, the host's `MIN_DISPLAY_SCALE`.
pub(crate) const MIN_SCALE_120THS: u32 = 30;

/// 16, the host's `MAX_DISPLAY_SCALE`.
pub(crate) const MAX_SCALE_120THS: u32 = 1_920;

/// What to tell the driver and the surface after a configure or a new scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScaleStep {
    /// The buffer's size in physical pixels, and the scale.
    pub(crate) configure: Configure,
    /// The logical size as the viewport's destination, if it changed.
    pub(crate) destination: Option<(i32, i32)>,
    /// The scale in 120ths, if it changed. The shell logs it.
    pub(crate) new_scale: Option<u32>,
}

/// What the compositor said about one window's scale, and what was last applied.
pub(crate) struct WindowScale {
    /// Whether the compositor offers `wp_viewporter`.
    viewporter: bool,
    /// The app's size for a new window, in logical units.
    start: (i32, i32),
    /// From `wp_fractional_scale_v1`, in 120ths.
    fractional: Option<u32>,
    /// From `wl_surface.preferred_buffer_scale`.
    preferred: Option<u32>,
    /// The registry names of the outputs the surface is on.
    entered: Batch<u32, MAX_OUTPUTS>,
    /// Whether the surface was on an output yet. Before that the scale is a guess.
    has_entered: bool,
    /// The last size that was accepted, in logical units.
    logical: Option<(i32, i32)>,
    /// Kept for a step after a new scale, which has no configure of its own.
    suspended: bool,
    /// In 120ths.
    applied: Option<u32>,
    destination: Option<(i32, i32)>,
}

impl WindowScale {
    pub(crate) fn new(viewporter: bool, start: (i32, i32)) -> WindowScale {
        WindowScale {
            viewporter,
            start,
            fractional: None,
            preferred: None,
            entered: Batch::default(),
            has_entered: false,
            logical: None,
            suspended: false,
            applied: None,
            destination: None,
        }
    }

    /// False if the scale is out of range.
    pub(crate) fn fractional_scale(&mut self, scale_120ths: u32) -> bool {
        let taken = (MIN_SCALE_120THS..=MAX_SCALE_120THS).contains(&scale_120ths);
        if taken {
            self.fractional = Some(scale_120ths);
        }
        taken
    }

    /// False if the factor is out of range.
    pub(crate) fn preferred_buffer_scale(&mut self, factor: i32) -> bool {
        let taken = integer_scale(factor);
        if taken.is_some() {
            self.preferred = taken;
        }
        taken.is_some()
    }

    /// False if `outputs` does not keep the output or the surface was on it already.
    pub(crate) fn entered(&mut self, name: u32, outputs: &Outputs) -> bool {
        let known = outputs.scale_of(name).is_some();
        let taken =
            known && !self.entered.iter().any(|held| held == name) && self.entered.push(name);
        self.has_entered |= taken;
        taken
    }

    /// False if the surface was not on the output.
    pub(crate) fn left(&mut self, name: u32) -> bool {
        self.entered.remove(&name)
    }

    /// The current scale in 120ths.
    pub(crate) fn scale_120ths(&self, outputs: &Outputs) -> u32 {
        if !self.viewporter {
            return SCALE_DENOMINATOR;
        }
        let of_outputs = || {
            if !self.has_entered {
                return outputs.largest_scale();
            }
            self.entered
                .iter()
                .filter_map(|name| outputs.scale_of(name))
                .max()
                .unwrap_or(1)
        };
        self.fractional
            .unwrap_or_else(|| SCALE_DENOMINATOR * self.preferred.unwrap_or_else(of_outputs))
    }

    /// Handles a toplevel configure. A side of 0 leaves the choice to the app, which keeps its last
    /// side or takes that of a new window. The driver would keep the last side in pixels, which is wrong
    /// after a new scale.
    ///
    /// If the size is invalid nothing changes here, and the driver refuses it too.
    pub(crate) fn configure(&mut self, asked: Configure, outputs: &Outputs) -> ScaleStep {
        self.suspended = asked.suspended;
        let scale_120ths = self.scale_120ths(outputs);
        let last = self.logical;
        let width = side(asked.width, last.map(|(w, _)| w), self.start.0);
        let height = side(asked.height, last.map(|(_, h)| h), self.start.1);
        let scale = if scale_120ths == SCALE_DENOMINATOR {
            UNSCALED
        } else {
            scale_120ths as f32 / SCALE_DENOMINATOR as f32
        };
        let configure = Configure {
            width: buffer_side(width, scale_120ths),
            height: buffer_side(height, scale_120ths),
            scale,
            suspended: asked.suspended,
        };
        let mut step = ScaleStep {
            configure,
            destination: None,
            new_scale: None,
        };
        if viewport_from_window(configure.width, configure.height, scale).is_none() {
            return step;
        }
        self.logical = Some((width, height));
        if self.viewporter && self.destination != Some((width, height)) {
            self.destination = Some((width, height));
            step.destination = self.destination;
        }
        if self.applied != Some(scale_120ths) {
            self.applied = Some(scale_120ths);
            step.new_scale = Some(scale_120ths);
        }
        step
    }

    /// Repeats the last configure if the scale changed. `None` before the first size.
    pub(crate) fn rescale(&mut self, outputs: &Outputs) -> Option<ScaleStep> {
        self.logical?;
        if self.applied == Some(self.scale_120ths(outputs)) {
            return None;
        }
        let keep = Configure {
            suspended: self.suspended,
            ..Configure::default()
        };
        Some(self.configure(keep, outputs))
    }
}

fn side(given: i32, last: Option<i32>, start: i32) -> i32 {
    if given != 0 {
        return given;
    }
    last.unwrap_or(start)
}

/// A logical side in physical pixels, rounded half away from zero as the fractional scale protocol
/// asks. At least 1 for a positive side, because the driver reads 0 as "not set".
pub(crate) fn buffer_side(logical: i32, scale_120ths: u32) -> i32 {
    let half = i64::from(SCALE_DENOMINATOR / 2);
    let scaled = i64::from(logical) * i64::from(scale_120ths);
    let mut px = (scaled + half).div_euclid(i64::from(SCALE_DENOMINATOR));
    if logical > 0 {
        px = px.max(1);
    }
    // -1 is refused like any side below 1.
    i32::try_from(px).unwrap_or(-1)
}
