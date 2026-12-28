//! Effects: the side effects that signals drive.

use super::Scope;
use super::runtime::{Kind, NodeId, with_runtime, with_runtime_of};

/// Runs `f` now, and again during [`Runtime::flush`](super::Runtime::flush) after a signal or memo
/// it read has changed.
///
/// Each run collects the dependencies afresh, so a branch that was not taken is not subscribed.
/// Signals, memos and effects created during a run are disposed before the next one. The effect
/// belongs to the current scope and stops when that scope is disposed.
///
/// If the current scope was already disposed, the effect never runs.
///
/// ```
/// use std::cell::RefCell;
/// use std::rc::Rc;
///
/// use framebind_core::{Runtime, effect, signal};
///
/// let runtime = Runtime::new();
/// let seen = Rc::new(RefCell::new(Vec::new()));
/// runtime.enter(|| {
///     let count = signal(1);
///     let log = seen.clone();
///     effect(move || log.borrow_mut().push(count.get()));
///     count.set(2);
/// });
/// runtime.flush();
/// assert_eq!(*seen.borrow(), [1, 2]);
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub fn effect(f: impl FnMut() + 'static) {
    add_effect(Box::new(f));
}

/// The part of [`effect`] that does not depend on the closure type, compiled once.
#[inline(never)]
fn add_effect(f: Box<dyn FnMut()>) {
    with_runtime(|rt| {
        let kind = Kind::Effect {
            f: Some(f),
            seq: rt.next_seq(),
            queued: false,
        };
        let id = rt.create(kind, rt.current_owner());
        rt.run_effect(id);
    });
}

/// An effect whose dependencies are collected outside its runs: [`Tracker::track`] subscribes it to
/// what a callback reads, and `on_change` runs at the next flush after one of those changed.
///
/// A run forgets the dependencies, so `on_change` runs once until the next `track`. A canvas uses
/// this: its paint callback runs inside the paint walk, and `on_change` asks for a repaint. The
/// tracker belongs to the current scope.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tracker {
    id: NodeId,
}

/// A [`Tracker`] in the current scope. Unlike [`effect`], `on_change` does not run now.
///
/// # Panics
///
/// Outside [`Runtime::enter`](super::Runtime::enter).
pub(crate) fn tracker(on_change: impl FnMut() + 'static) -> Tracker {
    with_runtime(|rt| {
        let kind = Kind::Effect {
            f: Some(Box::new(on_change)),
            seq: rt.next_seq(),
            queued: false,
        };
        Tracker {
            id: rt.create(kind, rt.current_owner()),
        }
    })
}

impl Tracker {
    /// Runs `f` with this tracker subscribed to exactly what `f` reads, and with `owner`, if alive,
    /// owning what it creates. Once the tracker is gone, `f` runs untracked.
    ///
    /// # Panics
    ///
    /// Outside the runtime that made the tracker.
    pub(crate) fn track<R>(self, owner: Option<Scope>, f: impl FnOnce() -> R) -> R {
        with_runtime_of(self.id, |rt| {
            let observer = rt.is_alive(self.id).then_some(self.id);
            if let Some(id) = observer {
                rt.forget_sources(id);
            }
            let owner = owner.map(Scope::id).filter(|&o| rt.is_alive(o));
            let value = rt.with_context(observer, owner, f);
            if let Some(id) = observer {
                rt.trim_sources(id);
            }
            value
        })
    }

    #[cfg(test)]
    pub(crate) fn sources(self) -> usize {
        with_runtime_of(self.id, |rt| rt.source_count(self.id))
    }
}

#[cfg(test)]
mod tests;
