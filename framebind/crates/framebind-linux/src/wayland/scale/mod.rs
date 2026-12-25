//! The window's scale on Wayland (desktop spec §12): which scale applies, the buffer's size in
//! physical pixels for the window's logical size, and the `wp_viewport` destination that maps
//! the buffer back to that size.
//!
//! The scale, first found first: `wp_fractional_scale_v1`'s preferred scale, in 120ths; else
//! `wl_surface.preferred_buffer_scale` (`wl_surface` version 6); else the largest integer scale
//! of the outputs the surface is on (`wayland::outputs`); else 1. Before the surface has
//! entered any output, the largest scale of the outputs bound stands in for the outputs it is
//! on: the first configure comes before the first `enter`, and with one output the guess is
//! exact, so the first frame is drawn at the scale it is shown at. Every scale is applied through
//! the viewport, the integer ones too, and the surface's buffer scale stays 1: a buffer scale
//! committed with a buffer whose sides are not a multiple of it is a fatal protocol error
//! (`invalid_size`), and the frame source can commit the old buffer after a scale change. So
//! without `wp_viewporter` the window stays at scale 1 ([`UNSCALED`]).
//!
//! `xdg_toplevel.configure` gives the size in the surface's logical units, which are dp; a side
//! of 0 leaves it to the app. [`WindowScale`] keeps the last logical size, so a new scale that
//! comes with no configure (a move to another output) sizes the buffer again from it: the
//! driver's own rule for a side of 0 keeps the last side in physical pixels, which a new scale
//! makes wrong. The buffer's side is the logical side times the scale, rounded half away from
//! zero, as the fractional scale protocol asks: truncated, it can be short of the surface.
//!
//! A compositor's numbers are hostile input (guideline 38): a scale outside the host's range
//! ([`MIN_SCALE_120THS`] to [`MAX_SCALE_120THS`], `MIN_DISPLAY_SCALE` to `MAX_DISPLAY_SCALE`;
//! an integer one outside 1..=`MAX_INTEGER_SCALE`) is refused and the last good one stays, and
//! a size the viewport step refuses keeps the last size and destination.

use framebind_host::driver::{Configure, DEFAULT_HEIGHT_DP, DEFAULT_WIDTH_DP, UNSCALED};
use framebind_host::host::viewport::viewport_from_window;

use crate::wayland::input::Batch;
use crate::wayland::outputs::{MAX_OUTPUTS, Outputs, integer_scale};

#[cfg(test)]
mod tests;

/// The denominator of `wp_fractional_scale_v1`'s scale: 120 is a scale of 1.
pub(crate) const SCALE_DENOMINATOR: u32 = 120;

/// The smallest fractional scale taken, in 120ths: `MIN_DISPLAY_SCALE` (0.25).
pub(crate) const MIN_SCALE_120THS: u32 = 30;

/// The largest fractional scale taken, in 120ths: `MAX_DISPLAY_SCALE` (16).
pub(crate) const MAX_SCALE_120THS: u32 = 1_920;

/// What a configure, or a new scale, asks of the driver and of the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScaleStep {
    /// The driver's configure: the buffer's size in physical pixels and the scale.
    pub(crate) configure: Configure,
    /// The viewport's new destination, the logical size, when it changed.
    pub(crate) destination: Option<(i32, i32)>,
    /// The scale in 120ths, when it is new to the driver: the shell logs it.
    pub(crate) new_scale: Option<u32>,
}

/// One window's scale: what the compositor said of it, and what was last applied.
pub(crate) struct WindowScale {
    /// The compositor offers `wp_viewporter`: without it the window stays unscaled.
    viewporter: bool,
    /// `wp_fractional_scale_v1`'s last good preferred scale, in 120ths.
    fractional: Option<u32>,
    /// `wl_surface.preferred_buffer_scale`'s last good factor.
    preferred: Option<u32>,
    /// The outputs the surface is on, by global name.
    entered: Batch<u32, MAX_OUTPUTS>,
    /// The surface has entered an output: from then on the outputs it is on decide, not the
    /// first guess.
    has_entered: bool,
    /// The last logical size the driver took.
    logical: Option<(i32, i32)>,
    /// Whether the last configure suspended the window: a new scale keeps it.
    suspended: bool,
    /// The scale in 120ths last given with a size the driver took.
    applied: Option<u32>,
    /// The destination last handed to the surface.
    destination: Option<(i32, i32)>,
}

impl WindowScale {
    /// A window's scale before any event, with or without `wp_viewporter`.
    pub(crate) fn new(viewporter: bool) -> WindowScale {
        WindowScale {
            viewporter,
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

    /// `wp_fractional_scale_v1.preferred_scale`: true when taken, false for a scale outside
    /// [`MIN_SCALE_120THS`] to [`MAX_SCALE_120THS`], which keeps the last.
    pub(crate) fn fractional_scale(&mut self, scale_120ths: u32) -> bool {
        let taken = (MIN_SCALE_120THS..=MAX_SCALE_120THS).contains(&scale_120ths);
        if taken {
            self.fractional = Some(scale_120ths);
        }
        taken
    }

    /// `wl_surface.preferred_buffer_scale`: true when taken, false for a factor outside
    /// 1..=`MAX_INTEGER_SCALE`, which keeps the last.
    pub(crate) fn preferred_buffer_scale(&mut self, factor: i32) -> bool {
        let taken = integer_scale(factor);
        if taken.is_some() {
            self.preferred = taken;
        }
        taken.is_some()
    }

    /// The surface entered the output `name`. False for an output `outputs` does not keep, or
    /// one entered already.
    pub(crate) fn entered(&mut self, name: u32, outputs: &Outputs) -> bool {
        let known = outputs.scale_of(name).is_some();
        let taken =
            known && !self.entered.iter().any(|held| held == name) && self.entered.push(name);
        self.has_entered |= taken;
        taken
    }

    /// The surface left the output `name`, or the output is gone. False when it was not on it.
    pub(crate) fn left(&mut self, name: u32) -> bool {
        self.entered.remove(&name)
    }

    /// The scale that applies now, in 120ths.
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

    /// The step for the toplevel's configure `asked`: its sides in logical units, 0 for one
    /// left to the app, which keeps the last side, or takes the default's before any. The
    /// configure the driver gets is in physical pixels at the scale that applies; a size the
    /// viewport step refuses changes nothing here, and the driver refuses it too.
    pub(crate) fn configure(&mut self, asked: Configure, outputs: &Outputs) -> ScaleStep {
        self.suspended = asked.suspended;
        let scale_120ths = self.scale_120ths(outputs);
        let last = self.logical;
        let width = side(asked.width, last.map(|(w, _)| w), DEFAULT_WIDTH_DP);
        let height = side(asked.height, last.map(|(_, h)| h), DEFAULT_HEIGHT_DP);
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

    /// The step after a scale event: `None` before the driver took a size, or when the scale
    /// that applies is the one it has. The last logical size and suspended state stay.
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

/// A logical side: `given`, or for 0 the `last` side, or the default's before any.
fn side(given: i32, last: Option<i32>, default_dp: i32) -> i32 {
    if given != 0 {
        return given;
    }
    last.unwrap_or(default_dp)
}

/// The buffer's side in physical pixels for a logical side at `scale_120ths`: rounded half away
/// from zero, and at least 1 for a positive side (a side of 1 dp at a scale under 0.5 rounds to
/// 0, which the driver would read as a side left to it). A side that is not positive, or too
/// large for `i32`, gives a value the viewport step refuses.
pub(crate) fn buffer_side(logical: i32, scale_120ths: u32) -> i32 {
    let half = i64::from(SCALE_DENOMINATOR / 2);
    let scaled = i64::from(logical) * i64::from(scale_120ths);
    let mut px = (scaled + half).div_euclid(i64::from(SCALE_DENOMINATOR));
    if logical > 0 {
        px = px.max(1);
    }
    // -1, like any side below 1, is refused by the viewport step.
    i32::try_from(px).unwrap_or(-1)
}
