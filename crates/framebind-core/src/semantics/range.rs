//! A numeric value inside a range, for [`Semantics::range`](crate::Semantics::range).

use std::cmp::Ordering;

/// Where a value sits between two ends, as a slider or a progress bar tells accessibility
/// services, with the step a single increment moves it by. Build it with
/// [`RangeValue::new`] and [`RangeValue::with_step`].
///
/// The tree gives the element's node these numbers only when they make sense: `value`, `min`
/// and `max` finite and `min` below `max`, else none of them; `value` clamped into
/// `min..=max`; and `step` only when it is finite and above 0. A range that breaks these is a
/// widget's bug, and the tree is still built.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RangeValue {
    /// The current value.
    pub value: f32,
    /// The lowest value.
    pub min: f32,
    /// The highest value.
    pub max: f32,
    /// How far one increment moves the value; `None` when the control sets no step.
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

    /// A copy with `step` as its step.
    #[must_use]
    pub const fn with_step(mut self, step: f32) -> RangeValue {
        self.step = Some(step);
        self
    }

    /// The range as the tree and an adjustable element use it: `None` when a number is not
    /// finite or `min` is not below `max`, else the range with `value` clamped into
    /// `min..=max` and a step that is not finite or not above 0 left off.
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
        // Compared so a NaN end fails it too (and `clamp` below never panics).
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
