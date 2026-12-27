//! Effects: the side effects (element property writes, in the element tree) that signals drive.

use super::Scope;
use super::runtime::{Kind, NodeId, with_runtime, with_runtime_of};

/// Runs `f` once now, then again during [`Runtime::flush`](super::Runtime::flush) after any
/// signal or memo it read changed.
///
/// Each run re-collects the dependencies, so a branch not taken is not subscribed. Signals,
/// memos and effects created during a run belong to that run and are disposed before the next
/// one, so re-running never leaks them. The effect itself belongs to the current scope and stops
/// for good when that scope is disposed.
///
/// If the current owner was already disposed (code still running in an effect that disposed its
/// own scope), the effect is freed at once and never runs.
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

/// Makes the effect and runs it. Apart from [`effect`], which is compiled for every closure, so
/// that an app holds it once.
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

/// An effect whose dependencies are collected outside its runs: [`Tracker::track`] subscribes
/// it to what a callback reads, and `on_change` runs at the next flush after one of those
/// changed. A run forgets them, as an effect run does, so `on_change` runs once per change
/// until the next `track`. A canvas tracks its paint callback this way: the callback must run
/// inside the paint walk, while `on_change` (asking for a repaint) runs in the flush.
///
/// It belongs to the current scope, like an effect, and never runs once that scope is gone.
/// Each `track` replaces the reads of the last one: the tracker is subscribed to exactly what
/// the latest `f` read. The lists keep their room, so tracking the same reads every frame
/// touches no heap.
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
    /// Runs `f` with this tracker subscribed to what it reads (and to nothing read before
    /// it), and `owner` (when alive) owning what it creates. Once the tracker is gone, `f` runs
    /// untracked.
    ///
    /// # Panics
    ///
    /// Outside the runtime that made the tracker.
    pub(crate) fn track<R>(self, owner: Option<Scope>, f: impl FnOnce() -> R) -> R {
        with_runtime_of(self.id, |rt| {
            let observer = rt.is_alive(self.id).then_some(self.id);
            // Only what `f` reads now counts: a source the last run read and this one does not
            // (a branch no longer taken, a signal since disposed) is dropped, so it neither
            // asks for a change nor piles up.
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

    /// How many sources the tracker is subscribed to now.
    #[cfg(test)]
    pub(crate) fn sources(self) -> usize {
        with_runtime_of(self.id, |rt| rt.source_count(self.id))
    }
}

#[cfg(test)]
mod tests;
