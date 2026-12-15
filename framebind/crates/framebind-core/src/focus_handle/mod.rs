//! Focus handles: a value an app keeps so that code can move the keyboard focus to an element
//! later (the keyboard's Next moving from one field to the next, a failed check returning the
//! focus to the field at fault), as a tap on it would.

use std::cell::{Cell, RefCell};
use std::fmt;

use crate::accessibility;
use crate::activation;
use crate::element::{ElementId, Tree};
use crate::reactive::{Signal, extension, on_cleanup, signal, untrack};
use crate::view::BuildCx;
// Named only by the doc links.
#[cfg(doc)]
use crate::{App, Env, PlatformRequest, Semantics};

/// A handle that moves the keyboard focus to the element it is bound to
/// ([`BuildCx::bind_focus_handle`]), as a tap on that element would.
///
/// `Copy`; made in the current scope, like a signal, and it dies with that scope. A request
/// ([`FocusHandle::focus`]) is applied in the flush that follows it, and only when a user
/// could focus the element then: attached to the root, not hidden or faded out (nor under an
/// element that is), not behind a shown [modal](Semantics::modal) element (as the tree stands
/// then, so a dialog the same handler built counts), not [disabled](Semantics::disabled), with
/// an [enabled value](BuildCx::bind_enabled) that reads true or none, and either a text input
/// whose buffer is alive, an element with a tap or activate handler, or an
/// [adjustable](BuildCx::on_adjust) element.
/// Otherwise nothing changes. An element scrolled out
/// of view qualifies: its scroller is asked to reveal it, as for Tab.
///
/// Its `Debug` output shows only the bound element's id (`None` when formatted outside the
/// runtime that made it, where it cannot be read).
#[derive(Clone, Copy)]
pub struct FocusHandle {
    binding: Signal<Binding>,
}

/// What a handle names: the element, and the focus signal of the [`BuildCx`] that bound it.
#[derive(Clone, Copy, Default)]
struct Binding {
    element: Option<ElementId>,
    focus: Option<Signal<Option<ElementId>>>,
}

/// The focus request waiting for the next flush: one per runtime, the last one wins.
#[derive(Default)]
struct FocusRequest(Cell<Option<ElementId>>);

impl FocusHandle {
    /// A handle bound to nothing, owned by the current scope: [`FocusHandle::focus`] does
    /// nothing until [`BuildCx::bind_focus_handle`] binds it.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter), as [`signal`] does.
    #[must_use]
    pub fn new() -> Self {
        FocusHandle {
            binding: signal(Binding::default()),
        }
    }

    /// Asks for the focus to move to the bound element in the flush that follows (every
    /// handler and [`App::update`] ends in one), where it is applied before the keyboard is
    /// told: a text input then gets [`PlatformRequest::StartInput`], as a tap on it does,
    /// and nothing else is opened. A text input that already has the focus, and that the
    /// keyboard was started for, gets [`PlatformRequest::ShowKeyboard`] instead, as a second
    /// tap on it does, so a keyboard the user closed opens again. Nothing happens when the
    /// element cannot take the focus then (see [`FocusHandle`]), when it is another element
    /// that already has it, or when the handle is bound to
    /// nothing (never bound, its element's view was rebuilt or removed, or its scope is
    /// gone). Of several requests before a flush, from any handles, the last one wins.
    ///
    /// It returns nothing because it cannot know yet: the tree is checked at the flush.
    /// A call reads one value and writes one cell; it allocates nothing, and a frame is
    /// asked for only when the focus moves.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter), or inside another runtime than the
    /// one that made the handle.
    pub fn focus(&self) {
        let element = untrack(|| self.binding.try_with(|b| b.element)).flatten();
        if let Some(e) = element {
            extension::<FocusRequest>().0.set(Some(e));
        }
    }

    /// Whether the bound element has the focus ([`Env::focus`]), read tracked: an effect or
    /// binding that calls it reruns when the focus moves (or the handle is bound again).
    /// False when the handle is bound to nothing or its scope is gone. It turns true after
    /// the flush that applied a request, not in the handler that called
    /// [`FocusHandle::focus`].
    ///
    /// # Panics
    ///
    /// As [`FocusHandle::focus`].
    #[must_use]
    pub fn is_focused(&self) -> bool {
        let Some(Binding {
            element: Some(e),
            focus: Some(focus),
        }) = self.binding.try_get()
        else {
            return false;
        };
        focus.try_get() == Some(Some(e))
    }
}

impl Default for FocusHandle {
    /// [`FocusHandle::new`].
    fn default() -> Self {
        FocusHandle::new()
    }
}

impl fmt::Debug for FocusHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let element = self.binding.peek().and_then(|b| b.element);
        f.debug_struct("FocusHandle")
            .field("element", &element)
            .finish()
    }
}

impl BuildCx<'_> {
    /// Binds `handle` to `e`: [`FocusHandle::focus`] then asks for the focus to move to `e`
    /// (this context's [`Env::focus`]). A later bind replaces the earlier one. When the scope
    /// current now goes (the view that built `e` is rebuilt or removed), the handle forgets
    /// `e`, unless it was bound to another element since. Binding rebuilds nothing.
    pub fn bind_focus_handle(&mut self, e: ElementId, handle: &FocusHandle) {
        let binding = handle.binding;
        let bound = Binding {
            element: Some(e),
            focus: Some(self.env.focus),
        };
        // One app per runtime, so one focus signal: the element alone tells a new binding.
        let same = untrack(|| binding.try_with(|b| b.element == Some(e) && b.focus.is_some()));
        if same == Some(false) {
            binding.try_update(|b| *b = bound);
        }
        on_cleanup(move || {
            if untrack(|| binding.try_with(|b| b.element == Some(e))) == Some(true) {
                binding.try_update(|b| b.element = None);
            }
        });
    }
}

/// What [`apply_request`] did with the waiting request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Applied {
    /// No request waited, it was refused, or the focus signal is gone.
    Nothing,
    /// The focus moved to the element: the write's effects need a flush.
    Moved,
    /// The element may take the focus and has it already.
    AlreadyFocused(ElementId),
}

/// Applies the waiting focus request, if any (see [`FocusHandle::focus`]): writes `focus` when
/// the element may take it ([`may_take_focus`]) and its [enabled value](BuildCx::bind_enabled)
/// lets a tap reach it, and it does not have it; [`Applied::Moved`] then, so the write's
/// effects run before the keyboard is told. Call inside
/// [`Runtime::enter`](crate::Runtime::enter), with no tree borrow held. Each flush looks the
/// request up (a short scan of the runtime's extensions); the app's first flush makes it.
pub(crate) fn apply_request(tree: &RefCell<Tree>, focus: Signal<Option<ElementId>>) -> Applied {
    let Some(e) = extension::<FocusRequest>().0.take() else {
        return Applied::Nothing;
    };
    let may = may_take_focus(&tree.borrow(), e);
    // Read with no tree borrow held: a memo may run app code.
    if !may || !activation::activation_open(tree, e) {
        return Applied::Nothing;
    }
    if untrack(|| focus.try_get()) == Some(Some(e)) {
        return Applied::AlreadyFocused(e);
    }
    if focus.try_set(Some(e)).is_some() {
        Applied::Moved
    } else {
        Applied::Nothing
    }
}

/// Whether a user could focus `e` now, decided from the tree as it stands, so what a handler
/// built before asking counts: it is [shown in the tree](accessibility::shown_in_tree) (attached, with
/// nothing hidden or faded out from it up), inside the [modal](Semantics::modal) element that
/// counts if there is one ([`accessibility::modal_in_tree`]), and
/// [focusable](accessibility::focusable) or [adjustable](accessibility::adjustable). It
/// need not have been painted. Call inside [`Runtime::enter`](crate::Runtime::enter).
fn may_take_focus(tree: &Tree, e: ElementId) -> bool {
    let Some(element) = tree.elements.get(e) else {
        return false;
    };
    let input_alive = element
        .text_input
        .as_ref()
        .is_some_and(|input| input.buffer.is_alive());
    accessibility::takes_control_focus(element, input_alive)
        && accessibility::shown_in_tree(tree, e)
        && accessibility::modal_in_tree(tree).is_none_or(|modal| tree.within(e, modal))
}

#[cfg(test)]
mod tests;
