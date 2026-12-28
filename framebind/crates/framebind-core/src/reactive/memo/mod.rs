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
/// Its function runs on the first read, and again on a read after a dependency changed. A memo that
/// an effect depends on is also brought up to date during
/// [`Runtime::flush`](super::Runtime::flush), and its dependants run only when the new value
/// differs from the old one. `Copy`, `!Send` and tied to its runtime, like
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

/// Creates a memo owned by the current scope or effect run. `f` first runs when the memo is read.
///
/// If the current scope was already disposed, the memo is dead from the start.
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

/// The part of [`memo`] that does not depend on the closure type, compiled once.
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

/// `PartialEq` for type-erased values.
fn eq_any<T: PartialEq + 'static>(a: &dyn Any, b: &dyn Any) -> bool {
    match (a.downcast_ref::<T>(), b.downcast_ref::<T>()) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

impl<T: 'static> Memo<T> {
    /// Returns a clone of the value and subscribes the running effect or memo. Recomputes first if
    /// a dependency changed.
    ///
    /// # Panics
    ///
    /// When the memo was disposed, is read by its own function, or its function panicked. Also
    /// outside [`Runtime::enter`](super::Runtime::enter) and inside another runtime than the
    /// memo's.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }

    /// Calls `f` with a reference to the value and subscribes the running effect or memo.
    ///
    /// # Panics
    ///
    /// As [`Memo::get`].
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f).expect(MEMO_DISPOSED)
    }

    /// [`Memo::get`], or `None` when the memo was disposed. For code that may outlive the memo's
    /// scope.
    ///
    /// # Panics
    ///
    /// As [`Memo::get`], except for a disposed memo.
    pub fn try_get(&self) -> Option<T>
    where
        T: Clone,
    {
        self.try_with(T::clone)
    }

    /// [`Memo::with`], or `None` without calling `f` when the memo was disposed.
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

    /// [`Memo::get`] without subscribing.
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

    /// Whether the memo still exists.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](super::Runtime::enter), or inside another runtime than the
    /// memo's.
    pub fn is_alive(&self) -> bool {
        with_runtime_of(self.id, |rt| rt.is_alive(self.id))
    }
}

#[cfg(test)]
mod tests;
