//! Signals: the writable state cells of the reactive graph.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

use super::runtime::{
    HandleMarker, Kind, NodeId, SIGNAL_DISPOSED, downcast, try_with_runtime_of, untrack,
    with_runtime, with_runtime_of,
};

/// A writable reactive value.
///
/// A `Copy` id into the runtime's arena. The signal belongs to the scope or effect run that created
/// it and dies with it. The `try_` methods return `None` on a dead signal, the others panic. Every
/// method panics inside another runtime's [`enter`](super::Runtime::enter).
///
/// It is `!Send`, because the runtime lives on the UI thread:
///
/// ```compile_fail,E0277
/// // signal_is_not_send
/// fn assert_send<T: Send>(_: T) {}
/// let rt = framebind_core::Runtime::new();
/// rt.enter(|| assert_send(framebind_core::signal(1)));
/// ```
///
/// The same code with a `Copy` bound compiles:
///
/// ```
/// fn assert_copy<T: Copy>(_: T) {}
/// let rt = framebind_core::Runtime::new();
/// rt.enter(|| assert_copy(framebind_core::signal(1)));
/// ```
pub struct Signal<T: 'static> {
    id: NodeId,
    _marker: HandleMarker<T>,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Signal<T> {}

impl<T> std::fmt::Debug for Signal<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Signal").field(&self.id).finish()
    }
}

/// Creates a signal owned by the current scope or effect run.
///
/// If the current scope was already disposed, the signal is dead from the start.
///
/// ```
/// use framebind_core::{Runtime, signal};
///
/// // An app has a runtime around every view, handler and binding; a plain test enters one.
/// Runtime::new().enter(|| {
///     let count = signal(1);
///     count.set(2);
///     count.update(|n| *n += 1);
///     assert_eq!(count.get(), 3);
/// });
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub fn signal<T: 'static>(value: T) -> Signal<T> {
    let value: Rc<dyn Any> = Rc::new(value);
    let id = with_runtime(|rt| rt.create(Kind::Signal { value: Some(value) }, rt.current_owner()));
    Signal {
        id,
        _marker: PhantomData,
    }
}

impl<T: 'static> Signal<T> {
    /// Returns a clone of the value and subscribes the running effect or memo.
    ///
    /// # Panics
    ///
    /// When the signal was disposed, inside its own [`Signal::update`], outside
    /// [`Runtime::enter`](super::Runtime::enter), or inside another runtime than the signal's.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }

    /// Calls `f` with a reference to the value and subscribes the running effect or memo.
    ///
    /// `f` may read this signal again. It may also [`set`](Signal::set) it, and keeps seeing the
    /// old value then. [`Signal::update`] panics there.
    ///
    /// # Panics
    ///
    /// As [`Signal::get`].
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f).expect(SIGNAL_DISPOSED)
    }

    /// [`Signal::get`] without subscribing.
    ///
    /// # Panics
    ///
    /// As [`Signal::get`].
    pub fn get_untracked(&self) -> T
    where
        T: Clone,
    {
        untrack(|| self.get())
    }

    /// [`Signal::get_untracked`], or `None` when the signal was disposed.
    ///
    /// # Panics
    ///
    /// As [`Signal::try_get`].
    pub fn try_get_untracked(&self) -> Option<T>
    where
        T: Clone,
    {
        untrack(|| self.try_get())
    }

    /// Replaces the value and marks every dependant dirty. Effects run at the next flush.
    ///
    /// Reuses the old value's allocation, except inside a [`Signal::with`] of the same signal. The
    /// old value is dropped before `set` returns.
    ///
    /// # Panics
    ///
    /// When the signal was disposed, outside [`Runtime::enter`](super::Runtime::enter), or inside
    /// another runtime than the signal's.
    pub fn set(&self, value: T) {
        self.try_set(value).expect(SIGNAL_DISPOSED);
    }

    /// Changes the value in place and marks every dependant dirty.
    ///
    /// # Panics
    ///
    /// When the signal was disposed, when `f` reads this signal, inside its own [`Signal::with`],
    /// outside [`Runtime::enter`](super::Runtime::enter), or inside another runtime than the
    /// signal's.
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        self.try_update(f).expect(SIGNAL_DISPOSED);
    }

    /// [`Signal::get`], or `None` when the signal was disposed. For code that may outlive the
    /// signal's scope, such as a handler or a timer.
    ///
    /// # Panics
    ///
    /// As [`Signal::get`], except for a disposed signal.
    pub fn try_get(&self) -> Option<T>
    where
        T: Clone,
    {
        self.try_with(T::clone)
    }

    /// [`Signal::with`], or `None` without calling `f` when the signal was disposed.
    ///
    /// # Panics
    ///
    /// As [`Signal::try_get`].
    pub fn try_with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        with_runtime_of(self.id, |rt| {
            // An `Rc` clone, so no runtime borrow is held while `f` runs.
            let value = rt.signal_value(self.id)?;
            rt.track(self.id);
            Some(f(downcast(&*value)))
        })
    }

    /// [`Signal::set`], or `None` when the signal was disposed. `value` is dropped then.
    ///
    /// # Panics
    ///
    /// As [`Signal::set`], except for a disposed signal.
    pub fn try_set(&self, value: T) -> Option<()> {
        let refused = with_runtime_of(self.id, |rt| rt.set_signal(self.id, value));
        // A refused value drops here, with no runtime borrow held: `Drop` is user code.
        refused.ok()
    }

    /// [`Signal::update`] that returns what `f` returns, or `None` without calling `f` when the
    /// signal was disposed.
    ///
    /// # Panics
    ///
    /// As [`Signal::update`], except for a disposed signal.
    pub fn try_update<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        with_runtime_of(self.id, |rt| {
            rt.update_signal(self.id, |value| f(downcast_mut(value)))
        })
    }

    /// Whether the signal still exists.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](super::Runtime::enter), or inside another runtime than the
    /// signal's.
    pub fn is_alive(&self) -> bool {
        with_runtime_of(self.id, |rt| rt.is_alive(self.id))
    }

    /// The value without subscribing, for `Debug` output. `None` also outside the signal's runtime
    /// and during thread teardown, where other reads panic. Still panics inside the signal's own
    /// [`Signal::update`].
    pub(crate) fn peek(&self) -> Option<T>
    where
        T: Clone,
    {
        let value = try_with_runtime_of(self.id, |rt| rt.signal_value(self.id)).flatten()?;
        Some(downcast::<T>(&*value).clone())
    }
}

fn downcast_mut<T: 'static>(value: &mut dyn Any) -> &mut T {
    value
        .downcast_mut()
        .expect("framebind-core: a handle's type always matches its slot")
}

#[cfg(test)]
mod tests;
