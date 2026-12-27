//! Memos: derived values that recompute only when needed and notify only on change.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

use super::runtime::{
    HandleMarker, Kind, MEMO_DISPOSED, NodeId, Value, downcast, untrack, with_runtime,
    with_runtime_of,
};

/// A derived reactive value.
///
/// Lazy: the function runs on the first read, and again on a read after a dependency changed.
/// A memo that something depends on is also brought up to date during
/// [`Runtime::flush`](super::Runtime::flush), and its dependants run only when the new value
/// differs (`PartialEq`) from the old one. `Copy`, `!Send` and tied to its runtime, like
/// [`Signal`](super::Signal).
pub struct Memo<T: 'static> {
    id: NodeId,
    _marker: HandleMarker<T>,
}

impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Memo<T> {}

impl<T> std::fmt::Debug for Memo<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Memo").field(&self.id).finish()
    }
}

/// Creates a memo owned by the current scope or effect run. `f` does not run until the memo is
/// read.
///
/// If the current owner was already disposed (code still running in an effect that disposed its
/// own scope), the memo is freed at once: the handle is dead.
///
/// ```
/// use framebind_core::{Runtime, memo, signal};
///
/// Runtime::new().enter(|| {
///     let name = signal(String::from("Ada"));
///     let long = memo(move || name.with(|n| n.len() > 3));
///     assert!(!long.get());
///     name.set(String::from("Grace"));
///     assert!(long.get());
/// });
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub fn memo<T: PartialEq + 'static>(f: impl Fn() -> T + 'static) -> Memo<T> {
    let compute: Rc<dyn Fn() -> Value> = Rc::new(move || Rc::new(f()) as Value);
    Memo {
        id: add_memo(compute, eq_any::<T>),
        _marker: PhantomData,
    }
}

/// Makes the memo's node. Apart from [`memo`], which is compiled for every closure, so that an app
/// holds it once.
#[inline(never)]
fn add_memo(compute: Rc<dyn Fn() -> Value>, eq: fn(&dyn Any, &dyn Any) -> bool) -> NodeId {
    let kind = Kind::Memo {
        value: None,
        compute,
        eq,
        computing: false,
    };
    with_runtime(|rt| rt.create(kind, rt.current_owner()))
}

/// Type-erased `PartialEq` for the stored values, so the runtime can compare without knowing `T`.
fn eq_any<T: PartialEq + 'static>(a: &dyn Any, b: &dyn Any) -> bool {
    match (a.downcast_ref::<T>(), b.downcast_ref::<T>()) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

impl<T: 'static> Memo<T> {
    /// Returns a clone of the current value (recomputing it first if a dependency changed) and
    /// subscribes the running effect or memo.
    ///
    /// # Panics
    ///
    /// When the memo was disposed, when it is read by its own function, outside
    /// [`Runtime::enter`](super::Runtime::enter), or inside another runtime than the one that
    /// made the memo.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }

    /// Calls `f` with a reference to the current value and subscribes the running effect or memo.
    ///
    /// # Panics
    ///
    /// As [`Memo::get`].
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f).expect(MEMO_DISPOSED)
    }

    /// [`Memo::get`], or `None` when the memo was disposed (before the read, or by its own
    /// function). For code that may outlive the memo's scope and should then do nothing.
    ///
    /// # Panics
    ///
    /// When the memo is read by its own function, when its function panicked, outside
    /// [`Runtime::enter`](super::Runtime::enter), or inside another runtime than the one that
    /// made the memo (a dead memo answers `None`, a foreign one panics).
    pub fn try_get(&self) -> Option<T>
    where
        T: Clone,
    {
        self.try_with(T::clone)
    }

    /// [`Memo::with`], or `None` (and `f` not called) when the memo was disposed.
    ///
    /// # Panics
    ///
    /// As [`Memo::try_get`].
    pub fn try_with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        with_runtime_of(self.id, |rt| {
            let value = rt.memo_value(self.id)?;
            Some(f(downcast(&*value)))
        })
    }

    /// Returns a clone of the current value (recomputing it first if a dependency changed)
    /// without subscribing anyone.
    ///
    /// # Panics
    ///
    /// As [`Memo::get`].
    pub fn get_untracked(&self) -> T
    where
        T: Clone,
    {
        untrack(|| self.get())
    }

    /// Whether the memo still exists (its scope has not been disposed).
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](super::Runtime::enter), or inside another runtime than the one
    /// that made the memo.
    pub fn is_alive(&self) -> bool {
        with_runtime_of(self.id, |rt| rt.is_alive(self.id))
    }
}

#[cfg(test)]
mod tests;
