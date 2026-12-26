//! The adjustable element ([`BuildCx::on_adjust`](crate::BuildCx::on_adjust)): a service's
//! Increment, Decrement and SetValue, and the adjustable keys, the step of
//! [`App::key_event`] after the claimed keys and before the arrows' focus moves.

use std::panic::{AssertUnwindSafe, catch_unwind};

use accesskit::{Action, ActionData};

use super::handlers::adjust_slot;
use super::{App, Routed};
use crate::accessibility;
use crate::element::ElementId;
use crate::semantics::{Adjust, RangeValue};
use crate::text_input::Key;

/// Page Up and Page Down move the value by the range's length over this many.
const PAGES_PER_RANGE: f32 = 10.0;

impl App {
    /// A service's `Increment`, `Decrement` or `SetValue` on `e`, which
    /// [`App::accessibility_action`] has found shown and not disabled. True when `e`'s handler
    /// ran. Refused: an `Increment` or `Decrement` with data, a `SetValue` without a number or
    /// with one that is not finite, an element that is not adjustable or has no usable range,
    /// and one whose enabled value reads false.
    pub(super) fn a11y_adjust(
        &self,
        e: ElementId,
        action: Action,
        data: Option<ActionData>,
    ) -> bool {
        let Some(range) = self.adjust_range(e) else {
            return false;
        };
        let adjust = match (action, data) {
            (Action::Increment, None) => Adjust::Increment,
            (Action::Decrement, None) => Adjust::Decrement,
            (Action::SetValue, Some(ActionData::NumericValue(v))) => match clamped(v, range) {
                Some(v) => Adjust::Set(v),
                None => return false,
            },
            _ => return false,
        };
        self.run_adjust(e, adjust)
    }

    /// The adjustable keys for the focused element (see
    /// [`BuildCx::on_adjust`](crate::BuildCx::on_adjust)): Unhandled when nothing is focused,
    /// the focused element is not shown, not adjustable or has no usable range, `key` is not
    /// one of them, or the handler did not run. Allocates nothing, and returns before any
    /// flush when the focus is not on an adjustable element with a range.
    pub(super) fn adjust_key(&self, key: Key) -> Routed {
        let focus = self.env.focus;
        let Some(e) = self.rt.enter(|| focus.get_untracked()) else {
            return Routed::Unhandled;
        };
        let range = {
            let tree = self.tree.borrow();
            if !accessibility::shown_or_new(&tree, &self.hits, e) {
                return Routed::Unhandled;
            }
            tree.elements.get(e).and_then(accessibility::adjust_range)
        };
        let Some(adjust) = range.and_then(|range| key_adjust(key, range)) else {
            return Routed::Unhandled;
        };
        let ran = catch_unwind(AssertUnwindSafe(|| self.run_adjust(e, adjust)));
        Routed::moved(self.flush_then_finish(ran))
    }

    /// `e`'s usable range while it is adjustable (see [`accessibility::adjust_range`]).
    fn adjust_range(&self, e: ElementId) -> Option<RangeValue> {
        let tree = self.tree.borrow();
        tree.elements.get(e).and_then(accessibility::adjust_range)
    }

    /// Calls `e`'s adjust handler with `adjust` while its enabled value reads true (read with
    /// no borrow held: a memo may run app code). True when the handler ran.
    fn run_adjust(&self, e: ElementId, adjust: Adjust) -> bool {
        if !self.activation_open(e) {
            return false;
        }
        self.call_at(e, &|el| Some(adjust_slot(el)), |h| h(adjust))
    }
}

/// `v` clamped into `range` and narrowed to `f32`; `None` when it is not finite. Clamped as
/// `f64` first, so a value past `f32::MAX` becomes the end, not infinity.
fn clamped(v: f64, range: RangeValue) -> Option<f32> {
    if !v.is_finite() {
        return None;
    }
    // Inside `min..=max`, two `f32`s, so the narrowing loses only precision.
    let narrowed = v.clamp(f64::from(range.min), f64::from(range.max)) as f32;
    Some(narrowed)
}

/// What an unmodified `key` asks of an adjustable element at `range`, or `None` for a key that
/// is not an adjustable key. Page Up and Page Down go a tenth of the range, clamped.
fn key_adjust(key: Key, range: RangeValue) -> Option<Adjust> {
    let page = (range.max - range.min) / PAGES_PER_RANGE;
    Some(match key {
        Key::Right | Key::Up => Adjust::Increment,
        Key::Left | Key::Down => Adjust::Decrement,
        Key::Home => Adjust::Set(range.min),
        Key::End => Adjust::Set(range.max),
        Key::PageUp => Adjust::Set((range.value + page).min(range.max)),
        Key::PageDown => Adjust::Set((range.value - page).max(range.min)),
        _ => return None,
    })
}
