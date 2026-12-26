//! An element a user raises or lowers: [`BuildCx::on_adjust`].

use super::{BuildCx, owned};
use crate::element::{AdjustHandler, ElementId};
use crate::semantics::Adjust;

impl BuildCx<'_> {
    /// Makes `e` adjustable: an accessibility service's increment, decrement and set value,
    /// and the adjustable keys while `e` has the focus, reach `f` as an [`Adjust`]. This is the
    /// base of a slider or a stepper: `f` moves the value (its own step for an `Increment` or
    /// a `Decrement`), and the element's [`Semantics::range`](crate::Semantics::range) tells
    /// services where the value is.
    ///
    /// An element with `on_adjust` takes the focus: it is a Tab stop, and a service may focus
    /// it, with or without a range. It offers no click unless it has something a click runs
    /// ([`on_activate`](Self::on_activate) or a tap handler).
    ///
    /// Nothing reaches `f` while `e` has no usable range (none, a number that is not finite, or
    /// a min not below its max), is [disabled](crate::Semantics::disabled), has an
    /// [enabled value](Self::bind_enabled) that reads false, or is not shown. The keys then go
    /// on as if `e` were not adjustable: with the enabled value false or no usable range, an
    /// arrow moves the focus on.
    ///
    /// - **A service** gets `Increment`, `Decrement` and `SetValue` on `e`'s node while it has
    ///   a usable range and is not disabled
    ///   ([`App::accessibility_action`](crate::App::accessibility_action)).
    ///   `Increment` and `Decrement` call `f` with [`Adjust::Increment`] and
    ///   [`Adjust::Decrement`]; `SetValue` calls it with [`Adjust::Set`] of the value clamped
    ///   into the range. A value that is not finite is refused.
    /// - **The keys**, while `e` has the focus and with no modifier: Right and Up call `f` with
    ///   `Increment`, Left and Down with `Decrement`, Home with `Set(min)`, End with `Set(max)`,
    ///   and Page Up and Page Down with `Set` of the value one tenth of the range up or down,
    ///   clamped into it. A repeat of a held key adjusts again. A [claim](Self::on_key) on `e`
    ///   or around it is asked first; the adjustable keys come before the arrows' focus moves,
    ///   so inside a [focus group](Self::set_focus_group) the focused adjustable element keeps
    ///   its arrows.
    ///
    /// One handler per element: a later call replaces the earlier one, which is dropped. It
    /// runs as the other handlers do (a fresh scope below the current one for each call).
    pub fn on_adjust(&mut self, e: ElementId, f: impl FnMut(Adjust) + 'static) {
        let mut handler: Option<AdjustHandler> = Some(Box::new(owned(f)));
        if let Some(element) = self.tree.borrow_mut().elements.get_mut(e) {
            std::mem::swap(&mut element.on_adjust, &mut handler);
        }
        // The replaced (or refused) handler is dropped with no borrow held.
        drop(handler);
    }
}
