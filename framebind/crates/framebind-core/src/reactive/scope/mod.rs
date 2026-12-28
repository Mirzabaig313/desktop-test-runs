//! Scopes own reactive nodes, so that an element subtree can be freed in one call.

use std::marker::PhantomData;

use super::runtime::{
    EnteredScope, Kind, NodeId, try_with_runtime_of, with_runtime, with_runtime_of,
};

const SCOPE_DISPOSED: &str = "scope used after it was disposed";

/// Owns the signals, memos, effects and child scopes created inside [`Scope::run`].
///
/// [`Scope::dispose`] frees all of them. Every effect and memo run also has a scope of its own,
/// disposed before the next run. `Copy`, `!Send` and tied to its runtime, like
/// [`Signal`](super::Signal).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Scope {
    id: NodeId,
    _marker: PhantomData<*const ()>,
}

impl Scope {
    fn from_id(id: NodeId) -> Self {
        Self {
            id,
            _marker: PhantomData,
        }
    }

    pub(super) fn id(self) -> NodeId {
        self.id
    }
}

/// Creates a scope owned by `parent`, or by the current owner for `None`. With no current owner it
/// is a root scope, like one from [`create_root_scope`].
///
/// A scope made inside an effect is disposed before the effect's next run. If the current owner was
/// already disposed, the new scope is dead from the start.
///
/// # Panics
///
/// When `parent` was disposed, outside [`Runtime::enter`](super::Runtime::enter), or inside
/// another runtime than the one that made `parent`.
pub fn create_scope(parent: Option<Scope>) -> Scope {
    let id = match parent {
        Some(parent) => with_runtime_of(parent.id, |rt| {
            assert!(rt.is_alive(parent.id), "{SCOPE_DISPOSED}");
            rt.create(Kind::scope(false), Some(parent.id))
        }),
        None => with_runtime(|rt| rt.create(Kind::scope(false), rt.current_owner())),
    };
    Scope::from_id(id)
}

/// Creates a scope that nothing owns. It lives until it is disposed or the runtime is dropped, even
/// when created inside an effect run.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub fn create_root_scope() -> Scope {
    Scope::from_id(with_runtime(|rt| rt.create(Kind::scope(false), None)))
}

/// A new scope below `owner`, or a root scope when there is none.
///
/// # Panics
///
/// When `owner` was disposed, or outside [`Runtime::enter`](super::Runtime::enter).
pub(crate) fn scope_below(owner: Option<Scope>) -> Scope {
    match owner {
        Some(owner) => create_scope(Some(owner)),
        None => create_root_scope(),
    }
}

/// Registers `f` to run when the current scope is disposed. Inside an effect or memo it also runs
/// before the next run.
///
/// Cleanups run untracked, before the scope's contents are freed: children first, then later
/// registrations first.
///
/// `f` is dropped without running when there is no current owner, when the runtime itself is
/// dropped, and when it is registered on a scope whose cleanups are running.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    with_runtime(|rt| rt.add_cleanup(Box::new(f)));
}

/// Whether the running effect or memo read a signal or memo that `scope` may outlive. False outside
/// one.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
#[cfg(debug_assertions)]
pub(crate) fn reads_below(scope: Scope) -> bool {
    with_runtime_of(scope.id, |rt| rt.reads_below(scope.id))
}

/// Whether the current owner was already disposed, by code that still runs in it. Nodes created now
/// are dead, and [`on_cleanup`] callbacks are dropped.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub(crate) fn owner_disposed() -> bool {
    with_runtime(|rt| rt.current_owner().is_some_and(|owner| !rt.is_alive(owner)))
}

impl Scope {
    /// The current owner: the scope inside [`Scope::run`], or that of the current effect or memo
    /// run. `None` at the top level.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](super::Runtime::enter).
    pub fn current() -> Option<Scope> {
        with_runtime(|rt| rt.current_scope()).map(Scope::from_id)
    }

    /// Runs `f` with this scope as the owner of everything it creates.
    ///
    /// `f` runs untracked, so building a subtree inside an effect does not subscribe the effect to
    /// what the subtree reads.
    ///
    /// # Panics
    ///
    /// When the scope was disposed, outside [`Runtime::enter`](super::Runtime::enter), or inside
    /// another runtime than the one that made the scope.
    pub fn run<R>(self, f: impl FnOnce() -> R) -> R {
        let _entered = self.enter();
        f()
    }

    /// The part of [`Scope::run`] before `f`, compiled once. Dropping the guard leaves the scope.
    #[inline(never)]
    pub(crate) fn enter(self) -> EnteredScope {
        EnteredScope::enter(self.id, SCOPE_DISPOSED)
    }

    /// Frees the scope and everything it owns, child scopes included. Disposing twice does nothing.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](super::Runtime::enter), or inside another runtime than the one
    /// that made the scope.
    pub fn dispose(self) {
        with_runtime_of(self.id, |rt| rt.dispose(self.id));
    }

    /// Whether the scope still exists.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](super::Runtime::enter), or inside another runtime than the one
    /// that made the scope.
    pub fn is_alive(self) -> bool {
        with_runtime_of(self.id, |rt| rt.is_alive(self.id))
    }
}

/// The scope that owns what should outlive the current handler or ticker call: the current owner,
/// or the scope one level above it inside a call scope (see [`CallScopes`]). An
/// [`after`](crate::after) timer set by a tap belongs there, so the next tap does not cancel it.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub(crate) fn lasting_owner() -> Option<Scope> {
    with_runtime(|rt| rt.lasting_owner()).map(Scope::from_id)
}

/// Runs each call of a handler or ticker in a fresh scope below the one it was registered in, and
/// disposes the previous call's scope first. What a call creates lives until the next call instead
/// of piling up. [`after`](crate::after) timers escape to the registering scope (see
/// [`lasting_owner`]).
///
/// Registered with no current scope, each call gets a root scope.
pub(crate) struct CallScopes {
    owner: Option<Scope>,
    last: Option<Scope>,
}

impl CallScopes {
    /// Call scopes below the current scope.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](super::Runtime::enter).
    pub(crate) fn new() -> CallScopes {
        CallScopes {
            owner: Scope::current(),
            last: None,
        }
    }

    /// Call scopes below `owner`, or root scopes for `None`.
    pub(crate) fn under(owner: Option<Scope>) -> CallScopes {
        CallScopes { owner, last: None }
    }

    /// Runs `f` in a fresh call scope. Returns `None` without calling `f` once the registering
    /// scope was disposed.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](super::Runtime::enter), or in another runtime than the one
    /// current when the `CallScopes` was made ([`CallScopes::new`] or [`CallScopes::under`]).
    pub(crate) fn run<R>(&mut self, f: impl FnOnce() -> R) -> Option<R> {
        let scope = self.open()?;
        let r = scope.run(f);
        self.free_when_empty(scope);
        Some(r)
    }

    /// Disposes the last call's scope and makes the next one. Not generic, so it is compiled once.
    #[inline(never)]
    fn open(&mut self) -> Option<Scope> {
        if let Some(last) = self.last.take() {
            last.dispose();
        }
        // Checked after the previous call's cleanups, which may have disposed the owner.
        if self.owner.is_some_and(|owner| !owner.is_alive()) {
            return None;
        }
        let id = with_runtime(|rt| rt.create(Kind::scope(true), self.owner.map(|owner| owner.id)));
        let scope = Scope::from_id(id);
        self.last = Some(scope);
        Some(scope)
    }

    /// Frees the scope of a call that made nothing, as most do.
    #[inline(never)]
    fn free_when_empty(&mut self, scope: Scope) {
        if with_runtime(|rt| rt.is_empty_scope(scope.id)) {
            self.last = None;
            scope.dispose();
        }
    }
}

impl Drop for CallScopes {
    /// Frees the last call's scope, which nothing else would do for a root. Does nothing outside
    /// its runtime. Runs that call's cleanups, so it panics if one of them does.
    fn drop(&mut self) {
        if let Some(last) = self.last.take() {
            try_with_runtime_of(last.id, |rt| rt.dispose(last.id));
        }
    }
}

#[cfg(test)]
mod tests;
