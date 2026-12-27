//! Scopes: ownership of reactive nodes, so an element subtree can be freed in one call.

use std::marker::PhantomData;

use super::runtime::{
    EnteredScope, Kind, NodeId, try_with_runtime_of, with_runtime, with_runtime_of,
};

const SCOPE_DISPOSED: &str = "scope used after it was disposed";

/// Owns the signals, memos, effects and child scopes created inside [`Scope::run`].
///
/// [`Scope::dispose`] frees all of them at once (an element subtree being removed). Every
/// effect and memo run also has its own scope, disposed before the next run, which is what
/// [`Scope::current`] returns inside it. `Copy`, `!Send` and tied to its runtime, like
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

fn new_scope_kind() -> Kind {
    Kind::Scope {
        cleanups: Vec::new(),
        call: false,
        provided: Box::default(),
    }
}

/// Creates a scope owned by `parent`, or with `None` by the current owner: the scope inside
/// [`Scope::run`], or the current effect or memo run (so a scope made inside an effect is
/// disposed before the effect's next run). With no current owner it is a root scope, as from
/// [`create_root_scope`].
///
/// If the current owner was already disposed (code still running in an effect that disposed its
/// own scope), the new scope is freed at once and is dead.
///
/// # Panics
///
/// When `parent` was disposed, outside [`Runtime::enter`](super::Runtime::enter), or inside
/// another runtime than the one that made `parent`.
pub fn create_scope(parent: Option<Scope>) -> Scope {
    let id = match parent {
        Some(parent) => with_runtime_of(parent.id, |rt| {
            assert!(rt.is_alive(parent.id), "{SCOPE_DISPOSED}");
            rt.create(new_scope_kind(), Some(parent.id))
        }),
        None => with_runtime(|rt| rt.create(new_scope_kind(), rt.current_owner())),
    };
    Scope::from_id(id)
}

/// Creates a scope that nothing owns: it lives until it is disposed itself (or the runtime is
/// dropped), even when created inside an effect run.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub fn create_root_scope() -> Scope {
    Scope::from_id(with_runtime(|rt| rt.create(new_scope_kind(), None)))
}

/// A new scope below `owner`, or a root scope when there is none. With `owner` from
/// [`lasting_owner`], a callback's scope that outlives the current handler or ticker call.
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

/// Registers `f` to run when the current owner is disposed: the scope inside [`Scope::run`]
/// when it is disposed, or, inside an effect or memo, before its next run (and when it is
/// disposed). Cleanups run before the scope's contents are freed, children first and later
/// registrations first, untracked.
///
/// With no current owner `f` never runs (it is dropped). Neither do cleanups still registered
/// when the runtime is dropped, nor ones registered on a scope while its cleanups are running.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    with_runtime(|rt| rt.add_cleanup(Box::new(f)));
}

/// Whether the running effect or memo read a signal or memo that `scope` outlives (see
/// `RuntimeInner::reads_below`). False outside one.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
#[cfg(debug_assertions)]
pub(crate) fn reads_below(scope: Scope) -> bool {
    with_runtime_of(scope.id, |rt| rt.reads_below(scope.id))
}

/// Whether the current owner was already disposed: code still running in an effect, or inside
/// [`Scope::run`], whose scope it disposed. Nodes created now are freed at once, and
/// [`on_cleanup`] callbacks are dropped without running.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub(crate) fn owner_disposed() -> bool {
    with_runtime(|rt| rt.current_owner().is_some_and(|owner| !rt.is_alive(owner)))
}

impl Scope {
    /// The current owner: the scope inside [`Scope::run`], the current effect or memo run's
    /// scope, or `None` at the top level.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](super::Runtime::enter).
    pub fn current() -> Option<Scope> {
        with_runtime(|rt| rt.current_scope()).map(Scope::from_id)
    }

    /// Runs `f` with this scope as the owner of everything it creates.
    ///
    /// `f` runs untracked: building a subtree inside an effect must not subscribe that effect
    /// to every signal the subtree reads while it is built.
    ///
    /// # Panics
    ///
    /// When the scope was disposed, outside [`Runtime::enter`](super::Runtime::enter), or inside
    /// another runtime than the one that made the scope.
    pub fn run<R>(self, f: impl FnOnce() -> R) -> R {
        let _entered = self.enter();
        f()
    }

    /// The part of [`Scope::run`] before `f`; dropping the guard is the part after it. Apart from
    /// `run`, which is compiled for every closure, so that an app holds it once.
    #[inline(never)]
    pub(crate) fn enter(self) -> EnteredScope {
        EnteredScope::enter(self.id, SCOPE_DISPOSED)
    }

    /// Frees everything this scope owns, including child scopes, and the scope itself. Its
    /// effects never run again. Disposing twice does nothing.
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

/// The scope that owns what should outlive the current handler or ticker call: the current
/// owner, or, inside a call scope (see [`CallScopes`]), the scope one level above it, where
/// the handler or ticker was made. An [`after`](crate::after) timer set by a tap handler
/// belongs there, so the next tap does not cancel it. One level only: a ticker made by a tap's
/// call lives in that call, and so do the timers its own calls set.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub(crate) fn lasting_owner() -> Option<Scope> {
    with_runtime(|rt| rt.lasting_owner()).map(Scope::from_id)
}

/// Runs each call of a handler (or a ticker) in a fresh scope below the scope current when it
/// was registered, and disposes the previous call's scope first. So what a call creates (a
/// signal, an effect, a spring) lives until the next call, as what an effect run creates lives
/// until the next run, instead of piling up in the registering scope for as long as it lives.
/// [`after`](crate::after) timers are the exception: they escape to the registering scope
/// ([`lasting_owner`]), so a timer set by one tap still fires after the next.
///
/// A call that made nothing has its scope freed at once. Registered with no current scope, each
/// call gets a root scope instead. The last call's scope is freed at the next call, or when the
/// handler is dropped (its element removed) while its runtime is current.
pub(crate) struct CallScopes {
    owner: Option<Scope>,
    last: Option<Scope>,
}

impl CallScopes {
    /// Call scopes below the scope current now.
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

    /// Call scopes below `owner`, or root call scopes with none. A `spawn`'s `done` runs in
    /// these, below the lasting owner of the code that called `spawn`, which is not always
    /// the scope current then (inside a handler's call it is the scope above).
    pub(crate) fn under(owner: Option<Scope>) -> CallScopes {
        CallScopes { owner, last: None }
    }

    /// Runs `f` in a fresh call scope; `None` (and `f` not called) once the registering scope
    /// was disposed.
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

    /// Disposes the last call's scope and makes the next one; `None` once the registering scope
    /// was disposed. Apart from [`CallScopes::run`], which is compiled for every handler, so that
    /// an app holds it once.
    #[inline(never)]
    fn open(&mut self) -> Option<Scope> {
        if let Some(last) = self.last.take() {
            last.dispose();
        }
        // After the previous call's cleanups, which may have disposed the owner.
        if self.owner.is_some_and(|owner| !owner.is_alive()) {
            return None;
        }
        let id = with_runtime(|rt| {
            let kind = Kind::Scope {
                cleanups: Vec::new(),
                call: true,
                provided: Box::default(),
            };
            rt.create(kind, self.owner.map(|owner| owner.id))
        });
        let scope = Scope::from_id(id);
        self.last = Some(scope);
        Some(scope)
    }

    /// Frees the scope of a call that made nothing (most of them), so it leaves none behind until
    /// the next one. Apart from [`CallScopes::run`], as [`CallScopes::open`] is.
    #[inline(never)]
    fn free_when_empty(&mut self, scope: Scope) {
        if with_runtime(|rt| rt.is_empty_scope(scope.id)) {
            self.last = None;
            scope.dispose();
        }
    }
}

impl Drop for CallScopes {
    /// Frees the last call's scope with the handler. Under a scope it would go with that scope
    /// anyway; with none (a root) nothing else would ever free it. The lookup never panics:
    /// outside its runtime (the handler dropped by another runtime, or at thread exit) the scope
    /// is left to its runtime's own drop. Disposing it runs that call's `on_cleanup` callbacks,
    /// so a cleanup that panics panics here.
    fn drop(&mut self) {
        if let Some(last) = self.last.take() {
            try_with_runtime_of(last.id, |rt| rt.dispose(last.id));
        }
    }
}

#[cfg(test)]
mod tests;
