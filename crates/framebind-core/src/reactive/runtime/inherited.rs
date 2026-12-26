//! Values a subtree inherits: [`provide_to`] keeps one on a scope of its own, and [`inherited`]
//! finds the nearest one up the owner chain.

use std::any::Any;
use std::rc::Rc;

use super::{Kind, Node, NodeId, RuntimeInner, with_runtime};
use crate::reactive::create_scope;

const PROVIDE_WITHOUT_OWNER: &str =
    "provide called with no current scope: call it while a view builds, or inside Scope::run";

/// Runs `f` in a new scope below the current one that keeps `value`, so [`inherited`] finds it
/// from everything `f` makes and from nothing else.
///
/// When the current scope was already disposed, nothing made now lasts: `value` drops and `f`
/// runs where it is.
///
/// # Panics
///
/// With no current scope, before anything is made (the new scope would be a root, which nothing
/// disposes), and outside [`Runtime::enter`](crate::Runtime::enter).
pub(crate) fn provide_to<T: 'static, R>(value: T, f: impl FnOnce() -> R) -> R {
    with_runtime(owner_to_provide_on);
    let scope = create_scope(None);
    if !scope.is_alive() {
        drop(value);
        return f();
    }
    scope.run(|| {
        provide_here(value);
        f()
    })
}

/// Keeps `value` on the current scope, in place of one of the same type there, which drops.
///
/// Private to the crate: a view has no scope of its own, so from a view this would reach the
/// view that builds it and that view's later children too. [`provide`](crate::provide) is the
/// public form. On a scope already disposed the value drops at once.
///
/// # Panics
///
/// With no current scope, and outside [`Runtime::enter`](crate::Runtime::enter).
pub(super) fn provide_here<T: 'static>(value: T) {
    with_runtime(|rt| {
        let owner = owner_to_provide_on(rt);
        // Dropped with no borrow held: its `Drop` is user code.
        drop(rt.keep_provided(owner, Rc::new(value)));
    });
}

fn owner_to_provide_on(rt: &RuntimeInner) -> NodeId {
    rt.current_owner().expect(PROVIDE_WITHOUT_OWNER)
}

/// The nearest value of type `T` that [`provide`](crate::provide) gave a view this code is in,
/// or `None` when there is none.
///
/// A lookup goes up the scopes, not the elements, and where it starts depends on the code:
///
/// - A view's function body, its build, an effect, a memo and a handler look from the scope
///   they were made in. An [`after`](crate::after) timer, a [`spawn`](crate::spawn)'s `done`
///   and a [`ui_channel`](crate::ui_channel)'s receiver do too; made inside a handler, they
///   look from that handler's scope.
/// - What is bound to an element (the children of
///   [`bind_children`](crate::BuildCx::bind_children) and
///   [`bind_keyed_children`](crate::BuildCx::bind_keyed_children), a visual, a layout, a canvas's
///   paint) looks from the scope that made the element, whichever scope bound it. So a
///   navigator's screens look from where the navigator was built, not from the screen that
///   pushed them, and a snackbar's button looks from the snackbar host, not from the code that
///   showed the snackbar.
/// - An [`on_cleanup`](crate::on_cleanup) callback, the `Default` of an
///   [`app_local`](crate::app_local) value and a [`create_root_scope`](crate::create_root_scope)
///   find nothing, nor does code still running in a scope that was disposed.
///
/// The lookup subscribes to nothing, makes no reactive node and touches no heap. It walks the
/// scopes between the caller and the value, so look once while building and keep what it gives,
/// rather than in a binding that runs each frame. The `Rc` keeps the value alive for as long as
/// it is held, past the end of its view too.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn inherited<T: 'static>() -> Option<Rc<T>> {
    with_runtime(RuntimeInner::nearest_provided)
}

impl RuntimeInner {
    /// Keeps `value` on the scope `owner`. Gives back what the caller drops once no borrow is
    /// held: the value of the same type that was there, or `value` when `owner` is gone.
    fn keep_provided<T: 'static>(&self, owner: NodeId, value: Rc<T>) -> Option<Rc<dyn Any>> {
        let mut graph = self.graph.borrow_mut();
        let Some(Node {
            kind: Kind::Scope { provided, .. },
            ..
        }) = graph.arena.get_mut(owner)
        else {
            return Some(value);
        };
        if let Some(kept) = provided.iter_mut().find(|kept| kept.is::<T>()) {
            return Some(std::mem::replace(kept, value));
        }
        let mut grown = std::mem::take(provided).into_vec();
        grown.reserve_exact(1);
        grown.push(value);
        *provided = grown.into_boxed_slice();
        None
    }

    /// The value of type `T` nearest to the current owner, from it up to its root.
    fn nearest_provided<T: 'static>(&self) -> Option<Rc<T>> {
        let graph = self.graph.borrow();
        let mut next = self.current_owner();
        while let Some(node) = next.and_then(|id| graph.arena.get(id)) {
            if let Kind::Scope { provided, .. } = &node.kind
                && let Some(found) = provided.iter().find(|kept| kept.is::<T>())
            {
                return Rc::clone(found).downcast().ok();
            }
            next = node.owner;
        }
        None
    }
}
