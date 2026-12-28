//! A value in a range, for [`Semantics::range`](crate::Semantics::range).

use std::cmp::Ordering;

/// The value of a slider or a progress bar between its two ends.
///
/// It reaches the accessibility tree only when all three numbers are finite and `min` is below
/// `max`. `value` is clamped to the range, and a `step` that is not positive and finite is left
/// out.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RangeValue {
    /// The current value.
    pub value: f32,
    /// The lowest value.
    pub min: f32,
    /// The highest value.
    pub max: f32,
    /// How far one increment moves the value.
    pub step: Option<f32>,
}

impl RangeValue {
    /// `value` between `min` and `max`, with no step.
    #[must_use]
    pub const fn new(value: f32, min: f32, max: f32) -> RangeValue {
        RangeValue {
            value,
            min,
            max,
            step: None,
        }
    }

    /// Sets the step.
    #[must_use]
    pub const fn with_step(mut self, step: f32) -> RangeValue {
        self.step = Some(step);
        self
    }

    /// The range as the accessibility tree uses it: `None` when it makes no sense, otherwise with
    /// `value` clamped and a bad step removed.
    pub(crate) fn checked(self) -> Option<RangeValue> {
        let RangeValue {
            value,
            min,
            max,
            step,
        } = self;
        if !(value.is_finite() && min.is_finite() && max.is_finite()) {
            return None;
        }
        if min.partial_cmp(&max) != Some(Ordering::Less) {
            return None;
        }
        Some(RangeValue {
            value: value.clamp(min, max),
            min,
            max,
            step: step.filter(|s| s.is_finite() && *s > 0.0),
        })
    }
}
