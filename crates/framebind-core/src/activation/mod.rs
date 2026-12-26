//! The enabled value an element's activation handlers follow ([`BuildCx::bind_enabled`]):
//! while it is false the core runs none of the element's tap, press, long press and
//! activation handlers, by touch, keyboard or accessibility action.

use std::cell::RefCell;

use crate::element::{ElementId, Tree};
use crate::gesture::{Action, PanPhase};
use crate::reactive::{Memo, Signal, untrack};
use crate::view::BuildCx;
// Named only by the doc links.
#[cfg(doc)]
use crate::{App, Env, Semantics};

/// What an element's activation handlers follow (see [`BuildCx::bind_enabled`]).
///
/// A `Copy` handle, stored as it is: no box, nothing allocated.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum EnabledValue {
    /// A signal the app or widget writes.
    Signal(Signal<bool>),
    /// A value derived from others; it recomputes once per change of its inputs, not per
    /// read.
    Memo(Memo<bool>),
}

impl From<Signal<bool>> for EnabledValue {
    fn from(signal: Signal<bool>) -> Self {
        EnabledValue::Signal(signal)
    }
}

impl From<Memo<bool>> for EnabledValue {
    fn from(memo: Memo<bool>) -> Self {
        EnabledValue::Memo(memo)
    }
}

impl EnabledValue {
    /// The value, tracked, for a widget's own bindings (a dimmed look); true once its scope
    /// is gone, as the core reads it then.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter) or in another runtime than the one
    /// that made the handle; for a [`Memo`], when its function panics or reads the memo itself.
    pub fn get(self) -> bool {
        let value = match self {
            EnabledValue::Signal(signal) => signal.try_get(),
            EnabledValue::Memo(memo) => memo.try_get(),
        };
        value.unwrap_or(true)
    }

    /// [`EnabledValue::get`] with no subscription: what dispatch reads.
    fn get_untracked(self) -> bool {
        untrack(|| self.get())
    }
}

impl BuildCx<'_> {
    /// Makes `e`'s activation handlers follow `enabled`: while it reads false, the core runs
    /// none of `e`'s [`on_tap`](BuildCx::on_tap), [`on_tap_at`](BuildCx::on_tap_at),
    /// [`on_double_tap_at`](BuildCx::on_double_tap_at),
    /// [`on_long_press`](BuildCx::on_long_press),
    /// [`on_long_press_at`](BuildCx::on_long_press_at),
    /// [`on_long_press_drag`](BuildCx::on_long_press_drag),
    /// [`on_secondary_click_at`](BuildCx::on_secondary_click_at) and
    /// [`on_activate`](BuildCx::on_activate), and no
    /// [`on_press_change`](BuildCx::on_press_change) with `true`, whether a touch, a key
    /// (Enter, Space, the D-pad centre) or an accessibility click asks. Enter or Space on `e`
    /// then goes to the system, and the accessibility click is refused, as for an element
    /// with nothing to run. A [`FocusHandle`](crate::FocusHandle) request for `e` is refused
    /// too, as a tap would run nothing. A key claim on `e` ([`on_key`](BuildCx::on_key)) is
    /// passed over, and the key goes on to the claim around it. An element without a call
    /// behaves as if its value were always true.
    ///
    /// **Presses.** `on_press_change(false)` always comes, so a pressed look begun while enabled
    /// always clears. The value is read at each dispatch: a press begun enabled whose value
    /// turns false runs no tap at its release and no long press at its timer; a press begun
    /// disabled whose value turns true taps at its release, with no pressed look. A
    /// long-press drag likewise gets no `Start` or `Update` while the value is false, but its
    /// `End` or `Cancel` always comes, so a drag under way when it turns false ends. The value
    /// keeps no record of what it refused: a drag whose long press was refused still gets its
    /// `End` (or `Cancel`) alone, as a long press released without a move already does.
    ///
    /// **What it leaves alone.** Pans ([`on_pan`](BuildCx::on_pan)),
    /// [`on_down`](BuildCx::on_down), Back, [`on_scroll_page`](BuildCx::on_scroll_page),
    /// the extra accessibility actions
    /// ([`accessibility_action`](BuildCx::accessibility_action)), the context-menu key, and the
    /// keys of a focused field and IME input. Nor does it change what a touch hits:
    /// `e` still takes the press (a tap on a disabled button never falls through to a
    /// tappable ancestor, as on Android), and [`Env::press`] is still written.
    ///
    /// **Not [`Semantics::disabled`].** The two are separate on purpose: a widget sets
    /// `Semantics::disabled` itself, which takes the element out of the focus order and the
    /// accessibility actions, and passes its enabled value here, which stops touch too. This
    /// call changes nothing in the accessibility tree or the focus order, so a control can be
    /// shown disabled to a screen reader and still, for example, explain itself on a tap.
    ///
    /// **Cost.** The value is read only at dispatch, with no tree borrow held (a [`Memo`] may
    /// recompute there and run app code), and never at rest: writing it schedules no frame
    /// and no rebuild in the core. A widget's own binding that reads it with
    /// [`EnabledValue::get`] (a dimmed look) repaints as any binding does. A signal read
    /// allocates nothing; a memo allocates only in the first read after one of its inputs, or an
    /// input of a memo it reads, changed.
    ///
    /// One value per element: a later call replaces the earlier one. A handle whose scope is
    /// gone reads true. A handle from another [`App`]'s runtime panics at dispatch.
    pub fn bind_enabled(&mut self, e: ElementId, enabled: impl Into<EnabledValue>) {
        let enabled = enabled.into();
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            element.enabled = Some(enabled);
        }
    }
}

/// Whether `e`'s activation handlers may run now: its enabled value reads true, or it has
/// none (see [`BuildCx::bind_enabled`]). The value is copied out under a short borrow and
/// read with none held, since a memo may run app code. Call it inside
/// [`Runtime::enter`](crate::Runtime::enter).
pub(crate) fn activation_open(tree: &RefCell<Tree>, e: ElementId) -> bool {
    let enabled = tree.borrow().elements.get(e).and_then(|el| el.enabled);
    enabled.is_none_or(EnabledValue::get_untracked)
}

/// The element whose enabled value decides whether `action` runs: the target of a press
/// (`on_press_change(false)` always runs), a tap, a double tap, a long press, or a long-press
/// drag's `Start` or `Update` (its `End` and `Cancel` always run). `None` for what the value does not
/// gate.
pub(crate) fn gated_target(action: &Action) -> Option<ElementId> {
    match *action {
        Action::Press(t, true)
        | Action::Tap(t, _)
        | Action::DoubleTap(t, _)
        | Action::LongPress(t, _) => Some(t),
        Action::LongPressDrag(t, e) if matches!(e.phase, PanPhase::Start | PanPhase::Update) => {
            Some(t)
        }
        Action::Press(_, false)
        | Action::LongPressDrag(..)
        | Action::Pan(..)
        | Action::DownEnd(_)
        | Action::StartTimer { .. }
        | Action::CancelTimers => None,
    }
}

#[cfg(test)]
mod tests;
