//! Focus handles: a value an app keeps so that code can move the keyboard focus to an element
//! later (the keyboard's Next moving from one field to the next, a failed check returning the
//! focus to the field at fault), as a tap on it would.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use crate::accessibility::{self, Member};
use crate::activation;
use crate::element::{Element, ElementId, Tree};
use crate::paint::Hit;
use crate::reactive::{Signal, create_scope, extension, on_cleanup, signal, untrack};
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
    /// The element bound before it, which the handle goes back to when `element` goes.
    before: Option<ElementId>,
    focus: Option<Signal<Option<ElementId>>>,
}

/// The focus request waiting for the next flush: one per runtime, the last one wins.
#[derive(Default)]
struct FocusRequest(Cell<Option<Request>>);

/// What a focus request asks for.
enum Request {
    /// The element a [`FocusHandle`] is bound to.
    Element(ElementId),
    /// A place in the focus order ([`move_focus`]), and what to do when nothing is there.
    To(FocusTo, Option<Box<dyn FnOnce()>>),
}

/// Where [`move_focus`] puts the keyboard focus. More places may come.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FocusTo {
    /// The first element that takes the focus inside the first of these that holds one (the
    /// element itself counts). It may be scrolled out of view or built by the same handler: its
    /// scroller then shows it.
    FirstIn(Vec<ElementId>),
    /// The one after the focused element inside this one, also when a scroller has it out of view.
    NextIn(ElementId),
    /// The one before the focused element inside this one, also when a scroller has it out of view.
    PreviousIn(ElementId),
    /// The next stop after this element and all it holds, as Tab goes on from it: round to the
    /// first stop when there is none after it.
    After(ElementId),
    /// The stop before this element, round to the last one when there is none.
    Before(ElementId),
}

/// Asks for the keyboard focus to move to `to` in the flush that follows, as
/// [`FocusHandle::focus`] does for one element: for a container that takes the arrow keys
/// ([`BuildCx::on_arrow_key`]) and knows its children, not the controls in them. Nothing happens
/// when there is no such element, or when a user could not focus it. Of several requests before a
/// flush, a handle's among them, the last one wins.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn move_focus(to: FocusTo) {
    ask(Request::To(to, None));
}

/// [`move_focus`], and `otherwise` when nothing at `to` takes the focus: another
/// [`move_focus`], say, or a scroll that builds more of a container and a request to look again.
/// `otherwise` runs in the same flush, once the effects before it ran and with no borrow held, and
/// what it writes is flushed before a request it makes is looked at. A request that another one
/// replaced, or that found something, drops `otherwise`. At most 32 requests in one flush go on
/// this way; what follows them is asked in the next flush.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn move_focus_or_else(to: FocusTo, otherwise: impl FnOnce() + 'static) {
    ask(Request::To(to, Some(Box::new(otherwise))));
}

/// Puts `request` in the place of the one waiting, which is dropped with no borrow held.
fn ask(request: Request) {
    extension::<FocusRequest>().0.set(Some(request));
}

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
            ask(Request::Element(e));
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
            ..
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
    /// `e`, unless it was bound to another element since, and names the element bound before it
    /// again when that one is still there. Binding rebuilds nothing.
    pub fn bind_focus_handle(&mut self, e: ElementId, handle: &FocusHandle) {
        let binding = handle.binding;
        let bound = Binding {
            element: Some(e),
            before: untrack(|| binding.try_with(|b| b.element)).flatten(),
            focus: Some(self.env.focus),
        };
        let tree = Rc::downgrade(self.tree);
        // One app per runtime, so one focus signal: the element alone tells a new binding.
        let same = untrack(|| binding.try_with(|b| b.element == Some(e) && b.focus.is_some()));
        if same == Some(false) {
            binding.try_update(|b| *b = bound);
        }
        on_cleanup(move || {
            if untrack(|| binding.try_with(|b| b.element == Some(e))) == Some(true) {
                // Alive still: a list's own row, once the pinned copy of it goes.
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

/// What [`apply_request`] did with the waiting request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Applied {
    /// No request waited, it was refused, or the focus signal is gone.
    Nothing,
    /// The focus moved to the element: the write's effects need a flush.
    Moved,
    /// The element may take the focus and has it already.
    AlreadyFocused(ElementId),
    /// Nothing took it, and what the request falls back to ran.
    FellBack,
}

/// The [`move_focus_or_else`](crate::move_focus_or_else) requests in one flush that may find
/// nothing and go on to what follows, beside
/// the rounds the app gives a focus that went bad.
pub(crate) const MAX_FOCUS_TRIES: usize = 32;

/// What `App::sync_input` did: whether a flush has to follow, and why.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Synced {
    Nothing,
    /// It wrote the focus signal or a buffer.
    Wrote,
    /// A focus request found nothing and ran what it falls back to.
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

/// Applies the waiting focus request, if any (see [`FocusHandle::focus`]): writes `focus` when
/// the element may take it ([`may_take_focus`]) and its [enabled value](BuildCx::bind_enabled)
/// lets a tap reach it, and it does not have it; [`Applied::Moved`] then, so the write's
/// effects run before the keyboard is told. Call inside
/// [`Runtime::enter`](crate::Runtime::enter), with no tree borrow held. Each flush looks the
/// request up (a short scan of the runtime's extensions); the app's first flush makes it.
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
                    // What it creates goes with it.
                    let scope = create_scope(None);
                    scope.run(|| untrack(otherwise));
                    scope.dispose();
                    return Applied::FellBack;
                }
            }
        }
    };
    let may = may_take_focus(&tree.borrow(), e);
    // A place in the focus order is found as Tab finds it, which asks no enabled value. Read with
    // no tree borrow held: a memo may run app code.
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

/// The element `to` names, with the focus on `now`.
fn place(tree: &Tree, hits: &[Hit], now: Option<ElementId>, to: &FocusTo) -> Option<ElementId> {
    let alive = |e: ElementId| tree.elements.get(e).is_some_and(input_alive);
    // On screen, or made by the handler that asked, besides what a scroller can show.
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

/// Whether `element` is a text input whose buffer is alive.
fn input_alive(element: &Element) -> bool {
    let input = element.text_input.as_ref();
    input.is_some_and(|input| input.buffer.is_alive())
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
    accessibility::takes_control_focus(element, input_alive(element))
        && accessibility::shown_in_tree(tree, e)
        && accessibility::modal_in_tree(tree).is_none_or(|modal| tree.within(e, modal))
}

#[cfg(test)]
mod tests;
