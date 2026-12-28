//! Focus handles, with which code moves the keyboard focus to an element as a tap would.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use crate::accessibility::{self, Member};
use crate::activation;
use crate::element::{Element, ElementId, Tree};
use crate::paint::Hit;
use crate::reactive::{Signal, create_scope, extension, on_cleanup, signal, untrack};
use crate::view::BuildCx;
#[cfg(doc)]
use crate::{App, Env, PlatformRequest, Semantics};

/// A handle that moves the keyboard focus to the element it is bound to with
/// [`BuildCx::bind_focus_handle`].
///
/// `Copy`, and owned by the scope it is made in, like a signal. A request ([`FocusHandle::focus`])
/// is applied in the flush that follows, and only if a user could focus the element then. The
/// element must be
///
/// - attached to the root, not hidden or faded out, nor inside an element that is,
/// - not behind a shown [modal](Semantics::modal) element, which may be a dialog the same handler
///   built,
/// - not [disabled](Semantics::disabled), and its [enabled value](BuildCx::bind_enabled) not false,
/// - a text input, an element with a tap or activate handler, or an
///   [adjustable](BuildCx::on_adjust) element.
///
/// An element that is scrolled out of view is revealed.
#[derive(Clone, Copy)]
pub struct FocusHandle {
    binding: Signal<Binding>,
}

#[derive(Clone, Copy, Default)]
struct Binding {
    element: Option<ElementId>,
    /// The handle goes back to this element when `element` goes.
    before: Option<ElementId>,
    focus: Option<Signal<Option<ElementId>>>,
}

/// The request waiting for the next flush. The last one wins.
#[derive(Default)]
struct FocusRequest(Cell<Option<Request>>);

enum Request {
    /// The element of a [`FocusHandle`].
    Element(ElementId),
    /// A place in the focus order, and what to do when nothing is there.
    To(FocusTo, Option<Box<dyn FnOnce()>>),
}

/// Where [`move_focus`] puts the keyboard focus.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FocusTo {
    /// The first element that takes the focus inside the first of these that holds one. The
    /// elements themselves count. It may be scrolled out of view or built by the same handler.
    FirstIn(Vec<ElementId>),
    /// The one after the focused element inside this one, also when it is scrolled out of view.
    NextIn(ElementId),
    /// The one before the focused element inside this one, also when it is scrolled out of view.
    PreviousIn(ElementId),
    /// The next stop after this element and its descendants, as Tab goes on from it. Wraps round to
    /// the first stop.
    After(ElementId),
    /// The stop before this element. Wraps round to the last stop.
    Before(ElementId),
}

/// Asks for the keyboard focus to move to `to` in the flush that follows. For a container that
/// handles the arrow keys ([`BuildCx::on_arrow_key`]) and knows its children but not the controls
/// in them. Nothing happens when a user could not focus an element there. The last request before a
/// flush wins, those of a [`FocusHandle`] included.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn move_focus(to: FocusTo) {
    ask(Request::To(to, None));
}

/// Like [`move_focus`], and runs `otherwise` when nothing at `to` takes the focus. It can call
/// [`move_focus`] for another place, or scroll to build more of a container and look again.
///
/// `otherwise` runs in the same flush. It is dropped when another request replaces this one. After
/// 32 such requests in one flush, the rest waits for the next flush.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn move_focus_or_else(to: FocusTo, otherwise: impl FnOnce() + 'static) {
    ask(Request::To(to, Some(Box::new(otherwise))));
}

fn ask(request: Request) {
    extension::<FocusRequest>().0.set(Some(request));
}

impl FocusHandle {
    /// A handle bound to nothing, owned by the current scope.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    #[must_use]
    pub fn new() -> Self {
        FocusHandle {
            binding: signal(Binding::default()),
        }
    }

    /// Asks for the focus to move to the bound element in the flush that follows. A text input then
    /// gets [`PlatformRequest::StartInput`]. If it already has the focus, it gets
    /// [`PlatformRequest::ShowKeyboard`], so a keyboard the user closed opens again.
    ///
    /// Nothing happens when the element cannot take the focus then (see [`FocusHandle`]) or the
    /// handle is bound to nothing. The last request before a flush wins, whichever handle it came
    /// from.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter), or inside another runtime than the one
    /// that made the handle.
    pub fn focus(&self) {
        let element = untrack(|| self.binding.try_with(|b| b.element)).flatten();
        if let Some(e) = element {
            ask(Request::Element(e));
        }
    }

    /// Whether the bound element has the focus. The read is tracked. A request shows here only
    /// after the flush that applied it. False when the handle is bound to nothing or its scope is
    /// gone.
    ///
    /// # Panics
    ///
    /// As [`FocusHandle::focus`].
    #[must_use]
    pub fn is_focused(&self) -> bool {
        let Some(Binding {
            element: Some(e),
            focus: Some(focus),
            ..
        }) = self.binding.try_get()
        else {
            return false;
        };
        focus.try_get() == Some(Some(e))
    }
}

impl Default for FocusHandle {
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
    /// Binds `handle` to `e`, in place of an earlier element. When the current scope is disposed,
    /// the handle goes back to the element bound before, if that is still there.
    pub fn bind_focus_handle(&mut self, e: ElementId, handle: &FocusHandle) {
        let binding = handle.binding;
        let bound = Binding {
            element: Some(e),
            before: untrack(|| binding.try_with(|b| b.element)).flatten(),
            focus: Some(self.env.focus),
        };
        let tree = Rc::downgrade(self.tree);
        // A runtime has one app and so one focus signal, which need not be compared.
        let same = untrack(|| binding.try_with(|b| b.element == Some(e) && b.focus.is_some()));
        if same == Some(false) {
            binding.try_update(|b| *b = bound);
        }
        on_cleanup(move || {
            if untrack(|| binding.try_with(|b| b.element == Some(e))) == Some(true) {
                // For example a list's own row, when its pinned copy goes.
                let alive = |e: &ElementId| {
                    let tree = tree.upgrade();
                    tree.is_some_and(|tree| tree.borrow().elements.contains(*e))
                };
                binding.try_update(|b| {
                    b.element = b.before.take().filter(alive);
                });
            }
        });
    }
}

/// What [`apply_request`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Applied {
    /// No request waited, or it was refused.
    Nothing,
    /// The focus moved, so the effects of the write need a flush.
    Moved,
    AlreadyFocused(ElementId),
    /// Nothing took the focus, and the request's fallback ran.
    FellBack,
}

/// The [`move_focus_or_else`](crate::move_focus_or_else) fallbacks that may run in one flush.
pub(crate) const MAX_FOCUS_TRIES: usize = 32;

/// What `App::sync_input` did, and so whether a flush has to follow.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Synced {
    Nothing,
    /// It wrote the focus signal or a buffer.
    Wrote,
    /// The fallback of a focus request ran.
    FellBack,
}

impl Synced {
    pub(crate) fn of(wrote: bool) -> Self {
        if wrote {
            Synced::Wrote
        } else {
            Synced::Nothing
        }
    }
}

/// Applies the waiting focus request. After [`Applied::Moved`] the effects have to run before the
/// keyboard is told. Call inside [`Runtime::enter`](crate::Runtime::enter), with the tree not
/// borrowed.
pub(crate) fn apply_request(
    tree: &RefCell<Tree>,
    hits: &[Hit],
    focus: Signal<Option<ElementId>>,
) -> Applied {
    let Some(request) = extension::<FocusRequest>().0.take() else {
        return Applied::Nothing;
    };
    let (e, by_place) = match request {
        Request::Element(e) => (e, false),
        Request::To(to, otherwise) => {
            let now = untrack(|| focus.try_get()).flatten();
            let found = place(&tree.borrow(), hits, now, &to);
            let found = found.filter(|&e| may_take_focus(&tree.borrow(), e));
            match (found, otherwise) {
                (Some(e), _) => (e, true),
                (None, None) => return Applied::Nothing,
                (None, Some(otherwise)) => {
                    // Disposes what the fallback creates.
                    let scope = create_scope(None);
                    scope.run(|| untrack(otherwise));
                    scope.dispose();
                    return Applied::FellBack;
                }
            }
        }
    };
    let may = may_take_focus(&tree.borrow(), e);
    // A place is found as Tab finds it, which asks no enabled value. The value is read with the
    // tree not borrowed, because a memo can run app code.
    if !may || !(by_place || activation::activation_open(tree, e)) {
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

/// The element that `to` names, with the focus on `now`.
fn place(tree: &Tree, hits: &[Hit], now: Option<ElementId>, to: &FocusTo) -> Option<ElementId> {
    let alive = |e: ElementId| tree.elements.get(e).is_some_and(input_alive);
    // On screen, or built by the handler that asked.
    let seen = |e| accessibility::shown_or_new(tree, hits, e);
    let find = |inside, wanted| accessibility::out_of_view(tree, &alive, inside, wanted, &seen);
    let past = |e, forward| {
        accessibility::focus_order(tree, hits, &alive, Some(e), false)
            .past(forward, |stop| tree.within(stop, e))
    };
    match to {
        FocusTo::FirstIn(elements) => elements.iter().find_map(|&e| find(e, Member::First)),
        FocusTo::NextIn(e) => find(*e, Member::After(now?)),
        FocusTo::PreviousIn(e) => find(*e, Member::Before(now?)),
        FocusTo::After(e) => past(*e, true),
        FocusTo::Before(e) => past(*e, false),
    }
}

fn input_alive(element: &Element) -> bool {
    let input = element.rare.text_input.as_ref();
    input.is_some_and(|input| input.buffer.is_alive())
}

/// Whether a user could focus `e` now. Reads the tree and not the last paint, so that it counts
/// what a handler built before it asked. Call inside [`Runtime::enter`](crate::Runtime::enter).
fn may_take_focus(tree: &Tree, e: ElementId) -> bool {
    let Some(element) = tree.elements.get(e) else {
        return false;
    };
    accessibility::takes_control_focus(element, input_alive(element))
        && accessibility::shown_in_tree(tree, e)
        && accessibility::modal_in_tree(tree).is_none_or(|modal| tree.within(e, modal))
}

#[cfg(test)]
mod tests;
