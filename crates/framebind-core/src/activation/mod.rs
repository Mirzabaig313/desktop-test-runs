//! The enabled value of an element ([`BuildCx::bind_enabled`]). While it is false, the element's
//! tap, press and activation handlers do not run.

use std::cell::RefCell;

use crate::element::{ElementId, Tree};
use crate::gesture::{Action, PanPhase};
use crate::reactive::{Memo, Signal, untrack};
use crate::view::BuildCx;
#[cfg(doc)]
use crate::{App, Env, Semantics};

/// The value an element's activation handlers follow (see [`BuildCx::bind_enabled`]).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum EnabledValue {
    /// A signal the app or a widget writes.
    Signal(Signal<bool>),
    /// A value derived from others.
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
    /// The value, tracked. True once its scope is gone.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter), or in another runtime than the one that
    /// made the handle. For a [`Memo`], also when its function panics or reads the memo itself.
    pub fn get(self) -> bool {
        let value = match self {
            EnabledValue::Signal(signal) => signal.try_get(),
            EnabledValue::Memo(memo) => memo.try_get(),
        };
        value.unwrap_or(true)
    }

    fn get_untracked(self) -> bool {
        untrack(|| self.get())
    }
}

impl BuildCx<'_> {
    /// Makes `e`'s activation handlers follow `enabled`. While it is false, a touch, a key or an
    /// accessibility click runs none of `e`'s [`on_tap`](BuildCx::on_tap),
    /// [`on_tap_at`](BuildCx::on_tap_at), [`on_double_tap_at`](BuildCx::on_double_tap_at),
    /// [`on_long_press`](BuildCx::on_long_press), [`on_long_press_at`](BuildCx::on_long_press_at),
    /// [`on_long_press_drag`](BuildCx::on_long_press_drag),
    /// [`on_secondary_click_at`](BuildCx::on_secondary_click_at) and
    /// [`on_activate`](BuildCx::on_activate). Key claims ([`on_key`](BuildCx::on_key)) on `e` are
    /// skipped, and [`FocusHandle`](crate::FocusHandle) requests for it are refused.
    ///
    /// The value is read each time a handler would run, so a press that begins while it is true and
    /// ends while it is false does not tap. What was begun is always ended:
    /// `on_press_change(false)` and a long-press drag's `End` or `Cancel` come whatever the value
    /// is.
    ///
    /// Everything else keeps working: pans ([`on_pan`](BuildCx::on_pan)),
    /// [`on_down`](BuildCx::on_down), Back, [`on_scroll_page`](BuildCx::on_scroll_page), the extra
    /// [`accessibility_action`](BuildCx::accessibility_action)s, the context-menu key, and the keys
    /// and IME input of a focused field. `e` still takes the press, so a tap on a disabled button
    /// does not reach a tappable ancestor.
    ///
    /// This does not change the accessibility tree or the focus order. A widget sets
    /// [`Semantics::disabled`] for those. A control can thus be shown as disabled and still explain
    /// itself on a tap.
    ///
    /// A write to the value asks for no frame. One value per element: a later call replaces the
    /// earlier one. A handle whose scope is gone reads true.
    pub fn bind_enabled(&mut self, e: ElementId, enabled: impl Into<EnabledValue>) {
        let enabled = enabled.into();
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            element.rare.enabled = Some(enabled);
        }
    }
}

/// Whether `e`'s activation handlers may run now. The value is read with the tree not borrowed,
/// because a memo can run app code. Call inside [`Runtime::enter`](crate::Runtime::enter).
pub(crate) fn activation_open(tree: &RefCell<Tree>, e: ElementId) -> bool {
    let enabled = tree.borrow().elements.get(e).and_then(|el| el.rare.enabled);
    enabled.is_none_or(EnabledValue::get_untracked)
}

/// The element whose enabled value decides whether `action` runs. `None` for an action that always
/// runs, such as the end of a press or of a drag.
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
