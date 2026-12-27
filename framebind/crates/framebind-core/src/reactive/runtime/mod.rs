//! The arena behind every reactive handle, and the flush loop.
//!
//! Every signal, memo, effect and scope is a [`Node`] in one generational arena. Handles are
//! `(index, generation)` pairs, so a handle to a freed slot stays detectably dead after the slot
//! is reused. Each id also names the runtime that made it, so a handle used inside another
//! runtime is caught instead of reading that runtime's slot. The arena sits behind a `RefCell`
//! inside [`RuntimeInner`], and the current runtime is the innermost one [`Runtime::enter`]
//! entered on this thread (a stack, so one app can drive another from inside a handler).
//!
//! Re-entrancy rule: no `RefCell` borrow is ever held while user code runs (effect and memo
//! functions, `with`/`update` closures, `PartialEq`, and `Drop` of values and closures). User
//! code may therefore read, write, create and dispose freely from inside any callback.
//!
//! Propagation is push-pull. A write marks direct dependants `Dirty`, walks through every memo
//! below them marking their dependants at least `Check`, and queues every effect it reaches. A
//! flush pulls: before a queued effect runs, the memos it read are brought up to date, and it
//! runs only if one of them (or a signal it read) actually changed.
//!
//! Ownership: every effect and memo run gets a fresh "run scope", which owns what the run
//! creates and is disposed before the next run. So the current owner is always a scope.
//!
//! Removal is linear in what is removed, whatever else exists: a list of 10,000 rows popped,
//! or 10,000 bindings on one signal, must not freeze a frame. So every edge knows where its
//! other end sits (a back-index), and is unlinked in constant time instead of by a search.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use framebind_text::hash::FxHashSet;

use crate::unwind::keep_first_panic;
use room::{Peaks, Queued, enqueue};

mod inherited;
mod room;

pub use inherited::inherited;
pub(crate) use inherited::provide_to;

/// Rounds one [`Runtime::flush`] runs before it gives up on effects that keep re-scheduling
/// each other (or themselves), reports `capped` and drops the rest.
pub(crate) const MAX_FLUSH_ROUNDS: u32 = 32;

const OUTSIDE_ENTER: &str = "framebind-core reactive API used outside Runtime::enter";
const APP_LOCAL_IN_TEARDOWN: &str = "app_local called while its runtime drops its app-local values";
pub(crate) const FOREIGN_HANDLE: &str =
    "framebind-core handle used outside the Runtime that made it";
pub(crate) const SIGNAL_DISPOSED: &str = "signal used after its scope was disposed";
const SIGNAL_IN_UPDATE: &str = "signal read while it is being updated";
const SIGNAL_IN_WITH: &str = "signal updated while it is being read";
pub(crate) const MEMO_DISPOSED: &str = "memo used after its scope was disposed";
const MEMO_CYCLE: &str = "memo read itself while computing";
const MEMO_NO_VALUE: &str = "memo has no value because its function panicked";

/// A child list shorter than this is never compacted: its dead entries cost less than a pass.
const COMPACT_MIN: usize = 32;
/// Up to this many sources, `subscribe` finds a duplicate read by scanning them; past it, by a
/// set (an effect reading thousands of signals must not cost a scan per read).
const SOURCE_SCAN_MAX: usize = 16;

/// A stored value. `Rc` rather than `Box` so a reader can hold the value while no runtime
/// borrow is held, and a nested read or a `set` of the same signal inside `with` still works.
pub(crate) type Value = Rc<dyn Any>;

thread_local! {
    /// The entered runtimes, innermost last.
    static CURRENT: RefCell<Vec<Rc<RuntimeInner>>> = const { RefCell::new(Vec::new()) };
}

#[cfg(debug_assertions)]
thread_local! {
    /// What runs now under [`read_only`] (a canvas's paint callback), if anything: creating a
    /// signal, memo or effect, or writing a signal, panics then. Debug builds only.
    static READ_ONLY: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Runs `f`, which may read signals and memos but must not create a signal, memo, effect or
/// scope, register a cleanup, or write a signal: debug builds panic if it does, naming `what`
/// (a canvas's paint callback runs inside the paint walk, every frame: a write would be lost or
/// loop, and anything made would pile up in the binding's scope). Only the runtime's own run
/// scope for a memo read for the first time is made. Release builds just run `f`.
pub(crate) fn read_only<R>(what: &'static str, f: impl FnOnce() -> R) -> R {
    #[cfg(debug_assertions)]
    {
        /// Puts the previous state back, on unwind too.
        struct Restore(Option<&'static str>);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = READ_ONLY.try_with(|r| r.set(self.0));
            }
        }
        let _restore = Restore(READ_ONLY.with(|r| r.replace(Some(what))));
        f()
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = what;
        f()
    }
}

/// Panics when code under [`read_only`] creates a signal, memo, effect or scope, registers a
/// cleanup, or writes a signal.
#[cfg(debug_assertions)]
fn assert_writable() {
    if let Some(what) = READ_ONLY.with(Cell::get) {
        panic!(
            "{what} created a signal, memo, effect or scope, registered a cleanup, or set a \
             signal: it may only read them"
        );
    }
}

/// Runtime ids, so a handle can tell its runtime from another. Never 0 (a dropped runtime's
/// emptied arena), and unique per process: two threads' runtimes never share one either.
static NEXT_RUNTIME: AtomicU32 = AtomicU32::new(1);

/// The marker every typed handle carries: `fn() -> T` keeps the handle `Copy` whatever `T` is,
/// and `*const ()` makes it `!Send`/`!Sync`, because the runtime lives on the UI thread only.
pub(crate) type HandleMarker<T> = std::marker::PhantomData<(fn() -> T, *const ())>;

/// A generational arena id. Equal ids always name the same node; a freed slot's generation
/// moves on, so old handles to it are dead. `runtime` names the runtime whose arena it is in.
#[derive(Clone, Copy, Debug, Eq, Hash)]
#[cfg_attr(not(test), derive(PartialEq))]
// In tests `PartialEq` is written out to count, and compares exactly the fields `Hash` hashes.
#[cfg_attr(
    test,
    expect(
        clippy::derived_hash_with_manual_eq,
        reason = "the test `PartialEq` compares exactly the fields `Hash` hashes"
    )
)]
pub(crate) struct NodeId {
    index: u32,
    generation: u32,
    runtime: u32,
}

#[cfg(test)]
thread_local! {
    /// Node id comparisons made on this thread (see [`Runtime::edge_visits`]).
    static NODE_COMPARES: Cell<usize> = const { Cell::new(0) };
}

/// The derived comparison, counted: every search of a subscriber or child list compares ids,
/// so the complexity tests see one that a change of the code brings back (a `retain` or a
/// `position` in place of a back-index), however it is written.
#[cfg(test)]
impl PartialEq for NodeId {
    fn eq(&self, other: &Self) -> bool {
        // `try_with`: ids are compared in destructors at thread exit too.
        let _ = NODE_COMPARES.try_with(|c| c.set(c.get() + 1));
        (self.index, self.generation, self.runtime)
            == (other.index, other.generation, other.runtime)
    }
}

/// How up to date a memo or effect is. Ordered: marking only ever raises it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Clean,
    /// A memo somewhere upstream may have changed; pull it before deciding.
    Check,
    /// A direct dependency changed; recompute or re-run.
    Dirty,
}

pub(crate) enum Kind {
    Scope {
        /// `on_cleanup` callbacks, run when the scope is disposed.
        cleanups: Vec<Box<dyn FnOnce()>>,
        /// One call of a handler or ticker (see `CallScopes`): disposed before the next call,
        /// so what lives longer (an `after` timer) is owned by the scope above it instead.
        call: bool,
        /// The values [`inherited`] finds here, at most one per type; they drop with the scope.
        /// A boxed slice, not a `Vec`: empty (nearly every scope) it has no heap block, and it
        /// leaves the size of a node as it is, which every signal pays for.
        provided: Box<[Rc<dyn Any>]>,
    },
    Signal {
        /// `None` only while `update` has the value out.
        value: Option<Value>,
    },
    Memo {
        /// `None` until the first computation.
        value: Option<Value>,
        compute: Rc<dyn Fn() -> Value>,
        eq: fn(&dyn Any, &dyn Any) -> bool,
        computing: bool,
    },
    Effect {
        /// `None` while the effect runs.
        f: Option<Box<dyn FnMut()>>,
        /// Creation order, which is the order effects run in within a flush round.
        seq: u64,
        /// Listed in `Graph::pending`: a write that reaches it again does not list it twice.
        /// Cleared when a round takes the queue.
        queued: bool,
    },
}

/// One end of a dependency edge: the node at the other end, and where this edge sits in that
/// node's list, so unlinking needs no search.
#[derive(Clone, Copy, Debug)]
struct Edge {
    node: NodeId,
    at: u32,
}

struct Node {
    kind: Kind,
    state: State,
    owner: Option<NodeId>,
    /// Where this node sits in its owner's `owned`.
    owner_slot: u32,
    /// Nodes disposed together with this one (a scope's contents, an effect run's creations),
    /// in creation order. A child disposed on its own leaves a `None` (the order of the rest is
    /// what cleanups run by), unless it is the last, which is popped with the gaps before it;
    /// the list is compacted in place once the gaps are most of it.
    owned: Vec<Option<NodeId>>,
    /// The `None`s in `owned`.
    owned_gaps: usize,
    /// What this memo or effect read in its last run, in the order it read them (memos are
    /// pulled in that order). `at` is the reader's index in the source's `subscribers`. A
    /// source freed meanwhile stays listed until the next run; its id is dead, so every use
    /// skips it. Emptied, not freed, before each run (see `Graph::unsubscribe`).
    sources: Vec<Edge>,
    /// The ids in `sources`, once a run read more than `SOURCE_SCAN_MAX` of them; emptied with
    /// `sources` and kept, so later runs index their reads in it from the first.
    source_set: Option<FxHashSet<NodeId>>,
    /// The memos and effects that read this node in their last run, in no particular order.
    /// `at` is this node's index in the reader's `sources`.
    subscribers: Vec<Edge>,
}

impl Node {
    fn new(kind: Kind, state: State, owner: Option<NodeId>, owner_slot: u32) -> Node {
        Node {
            kind,
            state,
            owner,
            owner_slot,
            owned: Vec::new(),
            owned_gaps: 0,
            sources: Vec::new(),
            source_set: None,
            subscribers: Vec::new(),
        }
    }
}

/// A list position as stored in an edge or a slot. Lists never outgrow the arena, whose
/// indices are `u32`.
fn position(len: usize) -> u32 {
    u32::try_from(len).expect("framebind-core: more than u32::MAX entries in one list")
}

/// Puts `value` in a signal's slot. The value goes into the box itself when nothing else holds
/// the box, so a set allocates nothing. Otherwise a new box takes its place: during the signal's
/// own `update` the slot is empty (this value then wins and the update's result is dropped), and
/// under a `with` the reader holds the box, which keeps the old value.
/// Gives back what is left to drop: the old value, moved out of its box, or the old box.
fn replace_value<T: 'static>(slot: &mut Option<Value>, value: T) -> (Option<T>, Option<Value>) {
    if let Some(place) = slot
        .as_mut()
        .and_then(Rc::get_mut)
        .and_then(|any| any.downcast_mut::<T>())
    {
        return (Some(std::mem::replace(place, value)), None);
    }
    (None, slot.replace(Rc::new(value)))
}

struct Slot {
    generation: u32,
    node: Option<Node>,
}

#[derive(Default)]
struct Arena {
    slots: Vec<Slot>,
    free: Vec<u32>,
    /// The runtime this arena belongs to, stamped on every id it hands out.
    runtime: u32,
}

impl Arena {
    fn insert(&mut self, node: Node) -> NodeId {
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.node = Some(node);
            return NodeId {
                index,
                generation: slot.generation,
                runtime: self.runtime,
            };
        }
        let index =
            u32::try_from(self.slots.len()).expect("framebind-core: more than u32::MAX nodes");
        self.slots.push(Slot {
            generation: 0,
            node: Some(node),
        });
        NodeId {
            index,
            generation: 0,
            runtime: self.runtime,
        }
    }

    fn slot(&self, id: NodeId) -> Option<&Slot> {
        self.slots
            .get(id.index as usize)
            .filter(|slot| slot.generation == id.generation && id.runtime == self.runtime)
    }

    fn get(&self, id: NodeId) -> Option<&Node> {
        self.slot(id).and_then(|slot| slot.node.as_ref())
    }

    fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        if id.runtime != self.runtime {
            return None;
        }
        self.slots
            .get_mut(id.index as usize)
            .filter(|slot| slot.generation == id.generation)
            .and_then(|slot| slot.node.as_mut())
    }

    fn remove(&mut self, id: NodeId) -> Option<Node> {
        if id.runtime != self.runtime {
            return None;
        }
        let slot = self
            .slots
            .get_mut(id.index as usize)
            .filter(|slot| slot.generation == id.generation)?;
        let node = slot.node.take()?;
        // A slot whose generation would wrap is retired, so an old handle can never match it.
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
            self.free.push(id.index);
        }
        Some(node)
    }
}

/// Everything behind the one `RefCell`.
///
/// The working lists of a write and a flush (the walk's stack and set, the queue, the round,
/// the pull's copies) belong to the graph and keep their room between uses, as each reader's
/// own lists do, so a write and the runs it causes allocate nothing once the lists have grown
/// to their size. The end of each flush bounds what they keep by the most any use needed since
/// the previous flush ended (see `room.rs`).
#[derive(Default)]
struct Graph {
    arena: Arena,
    /// Effects waiting for the next flush round, in the order they were reached. Each live
    /// effect is listed at most once (its `queued` flag); a disposed one may stay listed until
    /// the next round or compaction drops it (see `dead_pending`).
    pending: Vec<Queued>,
    /// Entries of `pending` whose effect was disposed since it was listed.
    dead_pending: usize,
    /// The room of the round a flush runs, kept between rounds and flushes.
    round_room: Vec<Queued>,
    /// The walk of [`Graph::mark_subscribers`]: its stack and the memos it passed.
    walk_stack: Vec<(NodeId, State)>,
    walk_visited: FxHashSet<NodeId>,
    /// The copies of a `Check` reader's sources that `update_if_necessary` pulls, one range
    /// per call on the stack (it recurses through memos).
    pull: Vec<NodeId>,
    /// The most each working list needed since the last flush ended.
    peaks: Peaks,
    next_seq: u64,
    /// Nodes visited by marking, to test that propagation stays linear.
    #[cfg(test)]
    mark_visits: usize,
    /// Edge and child-list entries moved while unlinking (a subscriber swapped into a gap, the
    /// children kept by a compaction); the entries inspected are the node id comparisons (see
    /// [`Runtime::edge_visits`]). To test that disposal stays linear.
    #[cfg(test)]
    edge_visits: usize,
    /// Source comparisons made by `subscribe`'s duplicate check, to test that it stays linear.
    #[cfg(test)]
    subscribe_compares: usize,
}

impl Graph {
    fn state(&self, id: NodeId) -> Option<State> {
        self.arena.get(id).map(|node| node.state)
    }

    #[cfg(test)]
    fn count_edge_visits(&mut self, n: usize) {
        self.edge_visits += n;
    }

    #[cfg(not(test))]
    fn count_edge_visits(&mut self, _: usize) {}

    #[cfg(test)]
    fn count_subscribe_compares(&mut self, n: usize) {
        self.subscribe_compares += n;
    }

    #[cfg(not(test))]
    fn count_subscribe_compares(&mut self, _: usize) {}

    /// Marks `id`'s direct subscribers `Dirty` and everything below a marked memo at least
    /// `Check`, and queues every effect reached.
    ///
    /// The walk goes through every memo below `id` whatever its state, instead of stopping at a
    /// memo that is already marked. Stopping there is only correct while "a non-clean memo has
    /// only non-clean, queued dependants" holds, and the flush cap and panics break that (they
    /// leave dirty memos above clean, unqueued effects). Walking the whole downstream graph needs
    /// no such invariant: every effect downstream of a write is queued by that write, so no
    /// effect can miss a change. `visited` keeps it linear in the size of that graph.
    ///
    /// The stack and `visited` are the graph's own, emptied after the walk and kept.
    fn mark_subscribers(&mut self, id: NodeId) {
        let mut stack = std::mem::take(&mut self.walk_stack);
        let mut visited = std::mem::take(&mut self.walk_visited);
        if let Some(node) = self.arena.get(id) {
            stack.extend(node.subscribers.iter().map(|sub| (sub.node, State::Dirty)));
        }
        let mut peak = stack.len();
        while let Some((id, state)) = stack.pop() {
            #[cfg(test)]
            {
                self.mark_visits += 1;
            }
            let Some(node) = self.arena.get_mut(id) else {
                continue;
            };
            node.state = node.state.max(state);
            match &mut node.kind {
                // Queued even when it was already marked: it may have been dropped from the
                // queue (cap, panic). An entry that turns out clean is skipped by the flush.
                Kind::Effect { seq, queued, .. } => enqueue(&mut self.pending, queued, *seq, id),
                Kind::Memo { .. } => {
                    if visited.insert(id) {
                        stack.extend(node.subscribers.iter().map(|sub| (sub.node, State::Check)));
                        peak = peak.max(stack.len());
                    }
                }
                Kind::Scope { .. } | Kind::Signal { .. } => {}
            }
        }
        self.peaks.walk_stack = self.peaks.walk_stack.max(peak);
        self.peaks.walk_visited = self.peaks.walk_visited.max(visited.len());
        visited.clear();
        self.walk_stack = stack;
        self.walk_visited = visited;
    }

    /// Marks `id`'s direct subscribers `Dirty` and queues the effects among them. Nothing here
    /// changes `id`'s subscriber list, so it is read in place.
    fn mark_direct_subscribers(&mut self, id: NodeId) {
        let count = self.arena.get(id).map_or(0, |node| node.subscribers.len());
        for i in 0..count {
            let Some(sub) = self
                .arena
                .get(id)
                .and_then(|node| node.subscribers.get(i))
                .map(|sub| sub.node)
            else {
                break;
            };
            #[cfg(test)]
            {
                self.mark_visits += 1;
            }
            let Some(node) = self.arena.get_mut(sub) else {
                continue;
            };
            node.state = State::Dirty;
            if let Kind::Effect { seq, queued, .. } = &mut node.kind {
                enqueue(&mut self.pending, queued, *seq, sub);
            }
        }
    }

    /// Records that `observer` read `source`. A source read again in the same run is found by
    /// a short scan, or by a set once the run read more than `SOURCE_SCAN_MAX` sources.
    fn subscribe(&mut self, observer: NodeId, source: NodeId) {
        let Some(at_source) = self
            .arena
            .get(source)
            .map(|s| position(s.subscribers.len()))
        else {
            return;
        };
        let Some(node) = self.arena.get_mut(observer) else {
            return;
        };
        let compares;
        let duplicate = match &mut node.source_set {
            Some(set) => {
                compares = 1;
                !set.insert(source)
            }
            None => {
                compares = node.sources.len();
                let found = node.sources.iter().any(|edge| edge.node == source);
                if !found && node.sources.len() == SOURCE_SCAN_MAX {
                    // The next scan would pass the limit: index what is there, and this one.
                    let mut set: FxHashSet<NodeId> =
                        node.sources.iter().map(|edge| edge.node).collect();
                    set.insert(source);
                    node.source_set = Some(set);
                }
                found
            }
        };
        if duplicate {
            self.count_subscribe_compares(compares);
            return;
        }
        let at_observer = position(node.sources.len());
        node.sources.push(Edge {
            node: source,
            at: at_source,
        });
        if let Some(source) = self.arena.get_mut(source) {
            source.subscribers.push(Edge {
                node: observer,
                at: at_observer,
            });
        }
        self.count_subscribe_compares(compares);
    }

    /// Removes `observer` from `edge.node`'s subscribers, where `edge` is the observer's entry
    /// for that source. Swaps the last subscriber into the gap and tells it its new place.
    fn unlink(&mut self, observer: NodeId, edge: Edge) {
        let Some(source) = self.arena.get_mut(edge.node) else {
            // Freed already: nothing lists the observer any more.
            return;
        };
        let at = edge.at as usize;
        if source.subscribers.get(at).map(|sub| sub.node) != Some(observer) {
            debug_assert!(
                false,
                "framebind-core: a subscriber edge lost its back-index"
            );
            return;
        }
        source.subscribers.swap_remove(at);
        let Some(&moved) = source.subscribers.get(at) else {
            return;
        };
        self.count_edge_visits(1);
        if let Some(reader) = self.arena.get_mut(moved.node)
            && let Some(back) = reader.sources.get_mut(moved.at as usize)
            && back.node == edge.node
        {
            back.at = position(at);
        }
    }

    /// Forgets what `id` read, so the next run subscribes afresh. It keeps the lists' room:
    /// `id`'s sources and the index of them are emptied in place, and each source's subscriber
    /// list only shrinks, so a reader that reads the same sources again (an effect re-run, a
    /// canvas each frame) subscribes with no allocation. [`Graph::trim_reader`] bounds the room
    /// after the run.
    fn unsubscribe(&mut self, id: NodeId) {
        let count = self.arena.get(id).map_or(0, |node| node.sources.len());
        for i in 0..count {
            let Some(edge) = self
                .arena
                .get(id)
                .and_then(|node| node.sources.get(i).copied())
            else {
                break;
            };
            // Updates the back-index of another reader only: a source lists `id` once.
            self.unlink(id, edge);
        }
        if let Some(node) = self.arena.get_mut(id) {
            node.sources.clear();
            if let Some(set) = &mut node.source_set {
                set.clear();
            }
        }
    }

    /// Adds `child` at the end of `owner`'s children; returns its place there.
    fn adopt(&mut self, owner: NodeId, child: NodeId) -> u32 {
        match self.arena.get_mut(owner) {
            Some(owner) => {
                owner.owned.push(Some(child));
                position(owner.owned.len() - 1)
            }
            None => 0,
        }
    }

    /// Takes `id` out of its owner's children, leaving a gap that keeps the others' order.
    /// Once the gaps are most of the list, it is compacted (amortised constant per removal).
    fn detach(&mut self, id: NodeId) {
        let Some((owner, slot)) = self
            .arena
            .get(id)
            .and_then(|node| Some((node.owner?, node.owner_slot as usize)))
        else {
            return;
        };
        let Some(parent) = self.arena.get_mut(owner) else {
            return;
        };
        // A run's previous children were taken out of the list before they are disposed, and
        // their places may hold new children by now: only clear a place that still holds `id`.
        if parent.owned.get(slot) != Some(&Some(id)) {
            return;
        }
        if slot + 1 == parent.owned.len() {
            // The last child (a call scope made and freed each frame): popped, with any gaps
            // before it, so making and freeing one leaves the list as it was.
            parent.owned.pop();
            while parent.owned.last() == Some(&None) {
                parent.owned.pop();
                parent.owned_gaps -= 1;
            }
            return;
        }
        parent.owned[slot] = None;
        parent.owned_gaps += 1;
        if parent.owned.len() >= COMPACT_MIN && parent.owned_gaps * 2 > parent.owned.len() {
            // In place: the list keeps its allocation.
            let mut owned = std::mem::take(&mut parent.owned);
            parent.owned_gaps = 0;
            owned.retain(Option::is_some);
            self.count_edge_visits(owned.len());
            for (i, &child) in owned.iter().flatten().enumerate() {
                if let Some(child) = self.arena.get_mut(child) {
                    child.owner_slot = position(i);
                }
            }
            if let Some(parent) = self.arena.get_mut(owner) {
                parent.owned = owned;
            }
        }
    }

    /// Takes the cleanups out of every scope in `root`'s subtree, parents before children and
    /// in registration order. `None` when `root` is already freed.
    fn take_cleanups(&mut self, root: NodeId) -> Option<Vec<Box<dyn FnOnce()>>> {
        self.arena.get(root)?;
        let mut cleanups = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.arena.get_mut(id) else {
                continue;
            };
            if let Kind::Scope { cleanups: own, .. } = &mut node.kind {
                cleanups.append(own);
            }
            // Reversed so the first-owned child is visited first.
            stack.extend(node.owned.iter().rev().flatten());
        }
        Some(cleanups)
    }

    /// Frees `root` and everything it owns. Returns the freed contents, which the caller drops
    /// once the borrow is released (their `Drop` is user code).
    ///
    /// Each freed node is unlinked from what it read. What read it keeps a dead entry until its
    /// next run (see `Node::sources`), so freeing a signal with many readers costs nothing per
    /// reader.
    fn remove_tree(&mut self, root: NodeId, garbage: &mut Vec<Kind>) {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.arena.remove(id) else {
                continue;
            };
            for &edge in &node.sources {
                self.unlink(id, edge);
            }
            // Its queue entry stays, dead (the id no longer matches), until the next round or a
            // compaction drops it: no search here.
            if let Kind::Effect { queued: true, .. } = node.kind {
                self.forget_pending();
            }
            stack.extend(node.owned.into_iter().flatten());
            garbage.push(node.kind);
        }
    }
}

pub(crate) struct RuntimeInner {
    /// Stamped on every id this runtime's arena hands out.
    id: u32,
    graph: RefCell<Graph>,
    /// The memo or effect whose reads are being recorded.
    observer: Cell<Option<NodeId>>,
    /// The scope, memo or effect that owns nodes created now.
    owner: Cell<Option<NodeId>>,
    flushing: Cell<bool>,
    /// Per-runtime services outside the graph (the animation clock), at most one per type,
    /// and the values of [`app_local`].
    extensions: RefCell<Vec<Rc<dyn Any>>>,
    /// Set by `Runtime`'s drop once the graph is gone, while it drops `extensions`: an
    /// [`app_local`] call then would make a value that outlives the list, so it panics.
    tearing_down: Cell<bool>,
}

/// What one [`Runtime::flush`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FlushReport {
    /// Effects that actually ran (an effect whose memos turned out unchanged is not counted).
    pub effects_run: u32,
    /// The flush stopped after 32 rounds with work left, which it dropped.
    /// Effects kept re-scheduling each other; the caller should report it.
    pub capped: bool,
}

/// Owns the reactive arena. One per app, used on the UI thread only (it is `!Send`). Several
/// may exist on one thread (one app driving another, desktop windows); each handle works only
/// while the runtime that made it is the current one.
pub struct Runtime {
    inner: Rc<RuntimeInner>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime").finish_non_exhaustive()
    }
}

impl Runtime {
    /// A runtime with no nodes yet.
    pub fn new() -> Self {
        let id = NEXT_RUNTIME.fetch_add(1, Ordering::Relaxed);
        let mut graph = Graph::with_working_room();
        graph.arena.runtime = id;
        Self {
            inner: Rc::new(RuntimeInner {
                id,
                graph: RefCell::new(graph),
                observer: Cell::new(None),
                owner: Cell::new(None),
                flushing: Cell::new(false),
                extensions: RefCell::new(Vec::new()),
                tearing_down: Cell::new(false),
            }),
        }
    }

    /// Makes this runtime current on this thread while `f` runs. Every reactive function needs
    /// a current runtime.
    ///
    /// Nested `enter` of the same runtime is fine. Entering another runtime inside `f` makes
    /// that one current until its `enter` returns (a second app built and driven from inside a
    /// handler of the first); this one is current again afterwards. A handle used while
    /// another runtime is current panics: see [`Signal`](super::Signal).
    pub fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let entered_here = CURRENT.with(|current| {
            let mut current = current.borrow_mut();
            if current.last().is_some_and(|rt| Rc::ptr_eq(rt, &self.inner)) {
                return false;
            }
            current.push(Rc::clone(&self.inner));
            true
        });
        // Leaves on unwind too, so a caught panic does not leave the runtime current. Built
        // only when entered here: a guard built and discarded would leave on drop.
        let _leave = if entered_here { Some(LeaveGuard) } else { None };
        f()
    }

    /// Runs queued effects in rounds. Within a round, each queued effect runs at most once, in
    /// creation order; writes made during a round queue the next round. After
    /// 32 rounds the rest is dropped and the report says `capped`.
    ///
    /// A flush called from inside a running flush (an effect calling it) does nothing: the
    /// outer flush already handles whatever is queued.
    ///
    /// # Panics
    ///
    /// When an effect, or a memo pulled for it, panics, `flush` catches the panic, keeps running
    /// the other effects of that round and the following rounds, and then re-raises the first
    /// panic (later ones are dropped). So one failing effect cannot starve its siblings. The
    /// effect that panicked stays alive, subscribed to what it (and the memos it read) read
    /// before the panic, and runs again when one of those changes; a memo whose function
    /// panicked is left dirty and recomputes on its next read. A cleanup of an effect's or a
    /// memo's previous run that panics comes before the rerun has read anything: the effect is
    /// queued again and runs in the next round, and the effects below the memo are queued and
    /// pull it, so both subscribe afresh.
    pub fn flush(&self) -> FlushReport {
        let (report, first_panic) = self.enter(|| {
            let rt = &*self.inner;
            if rt.flushing.replace(true) {
                return (FlushReport::default(), None);
            }
            let _done = FlushGuard(rt);
            let mut report = FlushReport::default();
            let mut first_panic = None;
            let mut rounds = 0;
            loop {
                let batch = rt.graph.borrow_mut().take_round();
                if batch.is_empty() {
                    rt.graph.borrow_mut().end_round(batch);
                    break;
                }
                if rounds == MAX_FLUSH_ROUNDS {
                    report.capped = true;
                    rt.drop_batch(batch);
                    break;
                }
                rounds += 1;
                rt.run_round(batch, &mut report, &mut first_panic);
            }
            rt.graph.borrow_mut().trim_working_lists();
            (report, first_panic)
        });
        // Re-raised outside `enter` and after `FlushGuard`, so the runtime is fully restored.
        if let Some(payload) = first_panic {
            panic::resume_unwind(payload);
        }
        report
    }

    #[cfg(test)]
    pub(crate) fn mark_visits(&self) -> usize {
        self.inner.graph.borrow().mark_visits
    }

    /// List entries inspected (node id comparisons, on this thread) and moved (see
    /// `Graph::edge_visits`) so far.
    #[cfg(test)]
    pub(crate) fn edge_visits(&self) -> usize {
        self.inner.graph.borrow().edge_visits + NODE_COMPARES.with(Cell::get)
    }

    #[cfg(test)]
    pub(crate) fn subscribe_compares(&self) -> usize {
        self.inner.graph.borrow().subscribe_compares
    }

    /// The longest list of owned children (dead entries included) of any live node.
    #[cfg(test)]
    pub(crate) fn longest_child_list(&self) -> usize {
        let graph = self.inner.graph.borrow();
        graph
            .arena
            .slots
            .iter()
            .filter_map(|s| s.node.as_ref())
            .map(|n| n.owned.len())
            .max()
            .unwrap_or(0)
    }

    /// The largest room of any live node's source list, and of any node's set of them.
    #[cfg(test)]
    pub(crate) fn largest_reader_room(&self) -> (usize, usize) {
        let graph = self.inner.graph.borrow();
        let nodes = || graph.arena.slots.iter().filter_map(|s| s.node.as_ref());
        let sources = nodes().map(|n| n.sources.capacity()).max().unwrap_or(0);
        let sets = nodes()
            .filter_map(|n| n.source_set.as_ref().map(FxHashSet::capacity))
            .max()
            .unwrap_or(0);
        (sources, sets)
    }

    /// The room of the graph's working lists: the walk's stack and set, the queue, the round
    /// and the pull's copies.
    #[cfg(test)]
    pub(crate) fn working_room(&self) -> [usize; 5] {
        let graph = self.inner.graph.borrow();
        [
            graph.walk_stack.capacity(),
            graph.walk_visited.capacity(),
            graph.pending.capacity(),
            graph.round_room.capacity(),
            graph.pull.capacity(),
        ]
    }

    /// The copies a pull holds now: none once every pull has returned or unwound.
    #[cfg(test)]
    pub(crate) fn pull_len(&self) -> usize {
        self.inner.graph.borrow().pull.len()
    }

    /// The room of each live effect's list of run scopes.
    #[cfg(test)]
    pub(crate) fn effect_owned_rooms(&self) -> Vec<usize> {
        let graph = self.inner.graph.borrow();
        graph
            .arena
            .slots
            .iter()
            .filter_map(|s| s.node.as_ref())
            .filter(|n| matches!(n.kind, Kind::Effect { .. }))
            .map(|n| n.owned.capacity())
            .collect()
    }

    /// Entries in the flush queue, disposed effects' included.
    #[cfg(test)]
    pub(crate) fn queue_len(&self) -> usize {
        self.inner.graph.borrow().pending.len()
    }

    #[cfg(test)]
    pub(crate) fn slot_count(&self) -> usize {
        self.inner.graph.borrow().arena.slots.len()
    }

    /// Live reactive nodes (scopes, signals, memos, effects).
    pub(crate) fn live_count(&self) -> usize {
        let graph = self.inner.graph.borrow();
        graph
            .arena
            .slots
            .iter()
            .filter(|s| s.node.is_some())
            .count()
    }
}

impl Drop for Runtime {
    /// Frees the arena's contents while this runtime is current and no borrow is held, so a
    /// stored value's or closure's `Drop` that calls the runtime still works and sees this
    /// runtime (an empty arena: every handle is dead). When another runtime is current (this
    /// one dropped inside `other.enter`), this one is entered for the drop and left after.
    /// Pending `on_cleanup` callbacks are dropped without running.
    fn drop(&mut self) {
        // `try_`: the thread-local may be gone at thread exit, or borrowed; then the contents
        // are dropped without a current runtime.
        let entered = CURRENT
            .try_with(|current| {
                current
                    .try_borrow_mut()
                    .map(|mut current| current.push(Rc::clone(&self.inner)))
                    .is_ok()
            })
            .unwrap_or(false);
        let _leave = entered.then_some(LeaveGuard);
        let contents = self
            .inner
            .graph
            .try_borrow_mut()
            .map(|mut graph| std::mem::take(&mut *graph))
            .ok();
        drop(contents);
        self.inner.tearing_down.set(true);
        // After the graph, and still current: an extension may hold user closures (timers).
        let extensions = self
            .inner
            .extensions
            .try_borrow_mut()
            .map(|mut extensions| std::mem::take(&mut *extensions))
            .ok();
        drop(extensions);
    }
}

/// Leaves the runtime an `enter` (or a drop) entered, on unwind too.
struct LeaveGuard;

impl Drop for LeaveGuard {
    fn drop(&mut self) {
        // Moved out before it drops, so the thread-local is not borrowed during the drop.
        // `try_`: never panic again while unwinding, nor at thread exit.
        let left = CURRENT
            .try_with(|current| current.try_borrow_mut().ok().and_then(|mut c| c.pop()))
            .ok()
            .flatten();
        drop(left);
    }
}

/// Puts a round's unprocessed effects back in the queue if a panic escapes the per-effect
/// `catch_unwind` (a safety net: nothing inside a round is expected to panic outside it).
struct RoundGuard<'a> {
    rt: &'a RuntimeInner,
    /// The round's effects not run yet, last first.
    batch: Vec<Queued>,
    current: Option<Queued>,
}

impl Drop for RoundGuard<'_> {
    fn drop(&mut self) {
        if self.batch.is_empty() && self.current.is_none() {
            return;
        }
        // `try_`: never panic again while unwinding. On unwind no borrow is held here anyway,
        // because every borrow is released before user code runs. An effect listed again
        // during the round is then listed twice; the next round keeps one (`take_round`).
        if let Ok(mut graph) = self.rt.graph.try_borrow_mut() {
            graph.pending.append(&mut self.batch);
            if let Some(entry) = self.current {
                graph.pending.push(entry);
            }
        }
    }
}

struct FlushGuard<'a>(&'a RuntimeInner);

impl Drop for FlushGuard<'_> {
    fn drop(&mut self) {
        self.0.flushing.set(false);
    }
}

/// Runs `f` without subscribing the running effect or memo to anything `f` reads.
///
/// # Panics
///
/// Outside [`Runtime::enter`].
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    with_runtime(|rt| rt.with_context(None, rt.owner.get(), f))
}

/// Calls `f` with the current runtime.
///
/// # Panics
///
/// Outside [`Runtime::enter`].
/// Calls `f` with the current runtime, for a handle with node `id`.
///
/// # Panics
///
/// Outside [`Runtime::enter`], or when `id` was made by another runtime than the current one.
pub(crate) fn with_runtime_of<R>(id: NodeId, f: impl FnOnce(&RuntimeInner) -> R) -> R {
    with_runtime(|rt| {
        if id.runtime != rt.id {
            panic!("{FOREIGN_HANDLE}");
        }
        f(rt)
    })
}

/// Calls `f` with the current runtime when it is the one that made `id`; `None` outside
/// [`Runtime::enter`], inside another runtime, or while the thread is being torn down. For
/// `Drop` code, which must never panic.
pub(crate) fn try_with_runtime_of<R>(id: NodeId, f: impl FnOnce(&RuntimeInner) -> R) -> Option<R> {
    let rt = CURRENT
        .try_with(|current| current.try_borrow().ok().and_then(|c| c.last().cloned()))
        .ok()
        .flatten()?;
    (rt.id == id.runtime).then(|| f(&rt))
}

/// The current runtime's id, for handles kept outside the arena (the animation clock's) to
/// check they are used in the runtime that made them.
///
/// # Panics
///
/// Outside [`Runtime::enter`].
pub(crate) fn current_runtime_id() -> u32 {
    with_runtime(|rt| rt.id)
}

pub(crate) fn with_runtime<R>(f: impl FnOnce(&RuntimeInner) -> R) -> R {
    f(&current_runtime())
}

/// The current runtime. A clone of the `Rc`, so the thread-local is not borrowed while user code
/// runs. Inlined, as every read of a signal comes through here.
#[inline]
fn current_runtime() -> Rc<RuntimeInner> {
    let rt = CURRENT.with(|current| current.borrow().last().cloned());
    rt.expect(OUTSIDE_ENTER)
}

/// The context of a scope whose code runs now: nothing observes, and the scope owns what is
/// made. Dropping it, on unwind too, puts the context before it back.
#[must_use = "dropping it leaves the scope"]
pub(crate) struct EnteredScope {
    rt: Rc<RuntimeInner>,
    observer: Option<NodeId>,
    owner: Option<NodeId>,
}

impl EnteredScope {
    /// Enters scope `id`.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`], when `id` was made by another runtime than the current one, or
    /// with `disposed` when the scope is gone.
    pub(super) fn enter(id: NodeId, disposed: &str) -> EnteredScope {
        let rt = current_runtime();
        if id.runtime != rt.id {
            panic!("{FOREIGN_HANDLE}");
        }
        assert!(rt.is_alive(id), "{disposed}");
        EnteredScope {
            observer: rt.observer.replace(None),
            owner: rt.owner.replace(Some(id)),
            rt,
        }
    }
}

impl Drop for EnteredScope {
    fn drop(&mut self) {
        self.rt.observer.set(self.observer);
        self.rt.owner.set(self.owner);
    }
}

/// The current runtime's extension of type `T`, made with `T::default()` on first use. Lives
/// as long as the runtime; the runtime drops it (while current) after its graph.
///
/// # Panics
///
/// Outside [`Runtime::enter`].
pub(crate) fn extension<T: Default + 'static>() -> Rc<T> {
    with_runtime(|rt| {
        let found = rt
            .extensions
            .borrow()
            .iter()
            .find_map(|e| Rc::clone(e).downcast::<T>().ok());
        found.unwrap_or_else(|| {
            let made = Rc::new(T::default());
            rt.extensions.borrow_mut().push(made.clone());
            made
        })
    })
}

/// The current app's value of type `T`, made with `T::default()` on first use and kept until
/// the app's runtime drops: state that belongs to one app, for code that must find it with no
/// handle (a free function such as a widget's `show_*`). The current app is the innermost
/// runtime [`Runtime::enter`] has entered on this thread now, so two apps on one thread (two
/// windows, two activities, an app built inside another's handler) each get their own value.
///
/// - **Key it with a private type.** The type is the key, one value per type per app. Wrap the
///   state in a type of your own crate (`struct MyHosts(RefCell<Vec<..>>)`), never a shared
///   type such as `String` or `Vec<u8>`, which another crate may pick too.
/// - **`Default` runs untracked and with no owner.** The effect or memo that asks first is not
///   subscribed to what `Default` reads, and a signal or scope `Default` makes lives as long as
///   the app, not as long as the scope that asked first. A value that needs arguments keeps an
///   `Option` or a `Cell` inside, filled by its owner. `Default` may call `app_local` for
///   another type; one that comes back to its own type, directly or through another type,
///   recurses until the stack overflows. A `Default` that panics stores nothing: the next call
///   makes the value afresh.
/// - **Borrow inside only to read or change.** The value comes as an `Rc`, not a borrow; a
///   `RefCell` inside it is borrowed only for the change, never across user code.
/// - **Teardown.** The value drops with its app's runtime, after every signal, memo, effect and
///   scope of the app, while that runtime is current: its `Drop` may call the reactive API and
///   finds every handle dead. A strong clone kept in a long-lived closure (an element's handler)
///   keeps the value until that closure drops, when no runtime may be current: keep a `Weak`,
///   or call `app_local` again, in place of a strong clone there. The `Drop` of an app-local
///   value must not call `app_local` (it panics).
/// - **Keys and secrets.** Keep no key material here. The value lives until the app drops, and a
///   lock does not clear it: [`wipe_sensitive`](crate::wipe_sensitive) reaches neither an
///   app-local value nor the app's signals. Keep a handle to a store that the lock clears, and
///   secret text in a `Signal` of an
///   [`EditBuffer::new_secret`](crate::EditBuffer::new_secret) that the lock sets to a new one.
///
/// A read after the first allocates nothing; the first read of a type makes one `Rc`, and grows
/// the list when its room runs out. The value
/// stays on the UI thread: an `Rc` is `!Send` whatever `T` is.
///
/// ```compile_fail,E0277
/// // app_local_is_not_send
/// fn assert_send<T: Send>(_: T) {}
/// #[derive(Default)]
/// struct Hosts(u32);
/// let rt = framebind_core::Runtime::new();
/// rt.enter(|| assert_send(framebind_core::app_local::<Hosts>()));
/// ```
///
/// The same code with a `Clone` bound compiles, so the failure above is the `Send` bound:
///
/// ```
/// fn assert_clone<T: Clone>(_: T) {}
/// #[derive(Default)]
/// struct Hosts(u32);
/// let rt = framebind_core::Runtime::new();
/// rt.enter(|| assert_clone(framebind_core::app_local::<Hosts>()));
/// ```
///
/// # Panics
///
/// Outside [`Runtime::enter`], and when called from the `Drop` of an app-local value while its
/// runtime drops them (in every build: a value made then would drop after the runtime is left,
/// where its own `Drop` would meet another app's runtime or none).
pub fn app_local<T: Default + 'static>() -> Rc<T> {
    with_runtime(|rt| {
        // Every build: a value made now would drop after the runtime is left.
        assert!(!rt.tearing_down.get(), "{APP_LOCAL_IN_TEARDOWN}");
        rt.with_context(None, None, extension::<T>)
    })
}

pub(crate) fn downcast<T: 'static>(value: &dyn Any) -> &T {
    value
        .downcast_ref()
        .expect("framebind-core: a handle's type always matches its slot")
}

/// Restores the observer and owner after a callback, on unwind too.
struct ContextGuard<'a> {
    rt: &'a RuntimeInner,
    observer: Option<NodeId>,
    owner: Option<NodeId>,
}

impl Drop for ContextGuard<'_> {
    fn drop(&mut self) {
        self.rt.observer.set(self.observer);
        self.rt.owner.set(self.owner);
    }
}

/// Puts a signal's value back if the `update` closure panics, so the signal stays usable.
struct UpdateGuard<'a> {
    rt: &'a RuntimeInner,
    id: NodeId,
    value: Option<Value>,
}

impl Drop for UpdateGuard<'_> {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            let leftover = self.rt.put_signal_value(self.id, value);
            drop(leftover);
        }
    }
}

/// Clears a memo's `computing` flag when its function returns or panics. On a panic it also
/// leaves the memo `Dirty`, so the next read computes it again instead of finding it clean
/// without a value.
///
/// A panic before its function started (a cleanup of the previous run) leaves the memo with no
/// sources, since the rerun forgot them first, so no write would reach its readers again. Then
/// the guard also marks everything below the memo and queues the effects it reaches, as a write
/// would: they pull the memo, which computes afresh and subscribes to what it reads.
struct MemoGuard<'a> {
    rt: &'a RuntimeInner,
    id: NodeId,
    /// The function was called.
    started: bool,
    finished: bool,
}

impl Drop for MemoGuard<'_> {
    fn drop(&mut self) {
        let Ok(mut graph) = self.rt.graph.try_borrow_mut() else {
            return;
        };
        if let Some(node) = graph.arena.get_mut(self.id) {
            if !self.finished {
                node.state = State::Dirty;
            }
            if let Kind::Memo { computing, .. } = &mut node.kind {
                *computing = false;
            }
        }
        if !self.started {
            graph.mark_subscribers(self.id);
        }
    }
}

/// Subscribes a memo's reader when bringing the memo up to date panicked.
struct SubscribeOnUnwind<'a> {
    rt: &'a RuntimeInner,
    observer: Option<NodeId>,
    source: NodeId,
    armed: bool,
}

impl Drop for SubscribeOnUnwind<'_> {
    fn drop(&mut self) {
        let Some(observer) = self.observer.filter(|_| self.armed) else {
            return;
        };
        if let Ok(mut graph) = self.rt.graph.try_borrow_mut() {
            graph.subscribe(observer, self.source);
        }
    }
}

/// Puts an effect's function back after it ran or panicked, so a panicking effect stays alive.
/// Drops it instead (outside the borrow) when the effect was disposed meanwhile.
///
/// A panic before the function started (a cleanup of the previous run) leaves the effect with no
/// sources, since the rerun forgot them first, so no write would reach it again. Then the guard
/// also marks it `Dirty` and queues it: the next round runs it, with nothing left to dispose,
/// and it subscribes afresh.
struct EffectGuard<'a> {
    rt: &'a RuntimeInner,
    id: NodeId,
    f: Option<Box<dyn FnMut()>>,
    /// The function was called.
    started: bool,
}

impl Drop for EffectGuard<'_> {
    fn drop(&mut self) {
        let Some(f) = self.f.take() else {
            return;
        };
        let leftover = match self.rt.graph.try_borrow_mut() {
            Ok(mut graph) => {
                let graph = &mut *graph;
                match graph.arena.get_mut(self.id) {
                    Some(Node {
                        kind:
                            Kind::Effect {
                                f: slot,
                                seq,
                                queued,
                            },
                        state,
                        ..
                    }) if slot.is_none() => {
                        *slot = Some(f);
                        if !self.started {
                            *state = State::Dirty;
                            enqueue(&mut graph.pending, queued, *seq, self.id);
                        }
                        None
                    }
                    _ => Some(f),
                }
            }
            Err(_) => Some(f),
        };
        drop(leftover);
    }
}

/// Drops one call's range of the graph's `pull` stack, also when a memo it pulls panics.
struct PullGuard<'a> {
    rt: &'a RuntimeInner,
    base: usize,
}

impl Drop for PullGuard<'_> {
    fn drop(&mut self) {
        let Ok(mut graph) = self.rt.graph.try_borrow_mut() else {
            return;
        };
        graph.pull.truncate(self.base);
    }
}

/// Gives an effect's or memo's emptied list of run scopes back to it, also when a cleanup of
/// the previous run panics, so its next run scope is added without allocating.
struct OwnedRoom<'a> {
    rt: &'a RuntimeInner,
    id: NodeId,
    owned: Vec<Option<NodeId>>,
}

impl Drop for OwnedRoom<'_> {
    fn drop(&mut self) {
        let mut owned = std::mem::take(&mut self.owned);
        owned.clear();
        let Ok(mut graph) = self.rt.graph.try_borrow_mut() else {
            return;
        };
        // Only into an empty list: the node is gone, or holds children made meanwhile, and
        // then the room is dropped here (an empty list: no user code runs).
        if let Some(node) = graph.arena.get_mut(self.id)
            && node.owned.capacity() == 0
        {
            node.owned = owned;
        }
    }
}

/// Frees a subtree after its cleanups ran, also when a cleanup panics.
struct DisposeGuard<'a> {
    rt: &'a RuntimeInner,
    id: NodeId,
}

impl Drop for DisposeGuard<'_> {
    fn drop(&mut self) {
        let mut garbage = Vec::new();
        {
            let Ok(mut graph) = self.rt.graph.try_borrow_mut() else {
                return;
            };
            if graph.arena.get(self.id).is_none() {
                return;
            }
            graph.detach(self.id);
            graph.remove_tree(self.id, &mut garbage);
        }
        // Includes cleanups registered while the cleanups ran: dropped without running.
        drop(garbage);
    }
}

impl RuntimeInner {
    pub(crate) fn current_owner(&self) -> Option<NodeId> {
        self.owner.get()
    }

    pub(crate) fn next_seq(&self) -> u64 {
        let mut graph = self.graph.borrow_mut();
        let seq = graph.next_seq;
        graph.next_seq += 1;
        seq
    }

    /// Adds a node owned by `owner` (`None`: a root, freed only by disposing it).
    ///
    /// When `owner` was already disposed (code still running in an effect that disposed its own
    /// scope), the node is freed at once and the returned id is dead: nothing created by a
    /// dying owner can outlive it.
    ///
    /// # Panics
    ///
    /// In debug builds, under [`read_only`].
    pub(crate) fn create(&self, kind: Kind, owner: Option<NodeId>) -> NodeId {
        #[cfg(debug_assertions)]
        assert_writable();
        self.insert(kind, owner)
    }

    /// [`RuntimeInner::create`] without the [`read_only`] check, for the nodes the runtime
    /// makes itself while code only reads: the run scope of a memo read for the first time.
    fn insert(&self, kind: Kind, owner: Option<NodeId>) -> NodeId {
        let state = match kind {
            // Not computed yet.
            Kind::Memo { .. } => State::Dirty,
            _ => State::Clean,
        };
        let mut graph = self.graph.borrow_mut();
        if owner.is_some_and(|owner| graph.arena.get(owner).is_none()) {
            let id = graph.arena.insert(Node::new(kind, state, None, 0));
            let freed = graph.arena.remove(id);
            drop(graph);
            drop(freed);
            return id;
        }
        let id = graph.arena.insert(Node::new(kind, state, owner, 0));
        if let Some(owner) = owner {
            let slot = graph.adopt(owner, id);
            if let Some(node) = graph.arena.get_mut(id) {
                node.owner_slot = slot;
            }
        }
        id
    }

    pub(crate) fn is_alive(&self, id: NodeId) -> bool {
        self.graph.borrow().arena.get(id).is_some()
    }

    /// Registers `f` on the current owner scope. With no owner (or a disposed one) `f` is
    /// dropped without running.
    ///
    /// # Panics
    ///
    /// In debug builds, under [`read_only`].
    pub(crate) fn add_cleanup(&self, f: Box<dyn FnOnce()>) {
        #[cfg(debug_assertions)]
        assert_writable();
        let rejected = {
            let mut graph = self.graph.borrow_mut();
            match self
                .owner
                .get()
                .and_then(|owner| graph.arena.get_mut(owner))
            {
                Some(Node {
                    kind: Kind::Scope { cleanups, .. },
                    ..
                }) => {
                    cleanups.push(f);
                    None
                }
                _ => Some(f),
            }
        };
        drop(rejected);
    }

    /// Whether `id` is a live scope that owns nothing, has no cleanups and keeps no provided
    /// value.
    pub(crate) fn is_empty_scope(&self, id: NodeId) -> bool {
        match self.graph.borrow().arena.get(id) {
            Some(Node {
                kind: Kind::Scope {
                    cleanups, provided, ..
                },
                owned,
                ..
            }) => cleanups.is_empty() && provided.is_empty() && owned.iter().all(Option::is_none),
            _ => false,
        }
    }

    /// The current owner, or, when that is a call scope, the scope one level above it (where
    /// the handler or ticker was made). Exactly one level: a ticker made in a tap's call has
    /// its calls' timers go with that tap's call, not with the element.
    pub(crate) fn lasting_owner(&self) -> Option<NodeId> {
        let owner = self.owner.get()?;
        match self.graph.borrow().arena.get(owner) {
            Some(Node {
                kind: Kind::Scope { call: true, .. },
                owner: above,
                ..
            }) => *above,
            _ => Some(owner),
        }
    }

    /// Whether the running effect or memo has read a node that `scope` outlives: one owned,
    /// through at least one scope or run in between, by `scope`, so it may be disposed while
    /// `scope` lives on. Nodes it made itself, or that its own owner made, are not counted:
    /// they live as long as it does. One owned by `scope` itself, by an ancestor of it or by
    /// an unrelated root lives at least as long, as far as can be told. A debug check (see
    /// `BuildCx::bind_semantics`): it walks each source's owners.
    #[cfg(debug_assertions)]
    pub(crate) fn reads_below(&self, scope: NodeId) -> bool {
        let Some(observer) = self.observer.get() else {
            return false;
        };
        let graph = self.graph.borrow();
        let Some(node) = graph.arena.get(observer) else {
            return false;
        };
        let own = node.owner;
        node.sources.iter().any(|edge| {
            let mut cur = graph.arena.get(edge.node).and_then(|n| n.owner);
            let mut first = true;
            // Owner chains end at a root; the bound is a second guard.
            for _ in 0..graph.arena.slots.len() {
                match cur {
                    None => return false,
                    Some(id) if id == observer || Some(id) == own => return false,
                    Some(id) if id == scope => return !first,
                    Some(id) => {
                        cur = graph.arena.get(id).and_then(|n| n.owner);
                        first = false;
                    }
                }
            }
            false
        })
    }

    /// How many sources `id` is subscribed to (0 once it is freed).
    #[cfg(test)]
    pub(crate) fn source_count(&self, id: NodeId) -> usize {
        self.graph
            .borrow()
            .arena
            .get(id)
            .map_or(0, |node| node.sources.len())
    }

    /// The current owner, which is always a scope (see the module docs).
    pub(crate) fn current_scope(&self) -> Option<NodeId> {
        self.owner.get().filter(|&owner| self.is_alive(owner))
    }

    /// Creates the fresh scope that owns one effect or memo run. Allowed under [`read_only`]:
    /// a memo's first read there runs it.
    fn new_run_scope(&self, runner: NodeId) -> NodeId {
        self.insert(
            Kind::Scope {
                cleanups: Vec::new(),
                call: false,
                provided: Box::default(),
            },
            Some(runner),
        )
    }

    /// Subscribes the running effect or memo (if any) to `source`.
    pub(crate) fn track(&self, source: NodeId) {
        let Some(observer) = self.observer.get() else {
            return;
        };
        self.graph.borrow_mut().subscribe(observer, source);
    }

    /// The signal's value, `None` once it was disposed.
    ///
    /// # Panics
    ///
    /// Inside the signal's own `update`.
    pub(crate) fn signal_value(&self, id: NodeId) -> Option<Value> {
        match self.graph.borrow().arena.get(id) {
            Some(Node {
                kind: Kind::Signal { value: Some(value) },
                ..
            }) => Some(Rc::clone(value)),
            Some(_) => panic!("{SIGNAL_IN_UPDATE}"),
            None => None,
        }
    }

    /// Replaces the signal's value: in its box when no reader holds the box (no allocation),
    /// else in a new box (see [`replace_value`]). The old value drops after the borrow. Hands
    /// `value` back when the signal was disposed, for the caller to drop outside the borrow.
    pub(crate) fn set_signal<T: 'static>(&self, id: NodeId, value: T) -> Result<(), T> {
        #[cfg(debug_assertions)]
        assert_writable();
        let old = {
            let mut graph = self.graph.borrow_mut();
            let Some(Node {
                kind: Kind::Signal { value: slot },
                ..
            }) = graph.arena.get_mut(id)
            else {
                return Err(value);
            };
            let old = replace_value(slot, value);
            graph.mark_subscribers(id);
            old
        };
        drop(old);
        Ok(())
    }

    /// Changes the signal's value in place; `None` (and `f` not called) once it was disposed.
    ///
    /// # Panics
    ///
    /// Inside the signal's own `update` or `with`.
    pub(crate) fn update_signal<R>(
        &self,
        id: NodeId,
        f: impl FnOnce(&mut dyn Any) -> R,
    ) -> Option<R> {
        #[cfg(debug_assertions)]
        assert_writable();
        let value = {
            let mut graph = self.graph.borrow_mut();
            match graph.arena.get_mut(id) {
                Some(Node {
                    kind: Kind::Signal { value: slot },
                    ..
                }) => slot.take().unwrap_or_else(|| panic!("{SIGNAL_IN_UPDATE}")),
                Some(_) => unreachable!("framebind-core: a signal handle always names a signal"),
                None => return None,
            }
        };
        let mut guard = UpdateGuard {
            rt: self,
            id,
            value: Some(value),
        };
        let Some(inner) = guard.value.as_mut().and_then(Rc::get_mut) else {
            // A `with` further up the stack still holds the value; mutating it under that
            // reader is not allowed. The guard puts the value back.
            panic!("{SIGNAL_IN_WITH}");
        };
        let r = f(inner);
        let value = guard.value.take();
        drop(guard);
        if let Some(value) = value {
            let leftover = self.put_signal_value(id, value);
            drop(leftover);
            self.graph.borrow_mut().mark_subscribers(id);
        }
        Some(r)
    }

    /// Returns the value back into a signal's empty slot, or hands it back when the signal was
    /// disposed (or `set`) meanwhile, for the caller to drop outside the borrow.
    fn put_signal_value(&self, id: NodeId, value: Value) -> Option<Value> {
        match self.graph.borrow_mut().arena.get_mut(id) {
            Some(Node {
                kind: Kind::Signal { value: slot },
                ..
            }) if slot.is_none() => {
                *slot = Some(value);
                None
            }
            _ => Some(value),
        }
    }

    /// Brings the memo up to date, subscribes the observer, and returns its value; `None` when
    /// the memo was disposed (before the read, or by its own function).
    ///
    /// # Panics
    ///
    /// When the memo reads itself, or its function panicked and it has no value.
    pub(crate) fn memo_value(&self, id: NodeId) -> Option<Value> {
        match self.graph.borrow().arena.get(id) {
            Some(Node {
                kind: Kind::Memo {
                    computing: true, ..
                },
                ..
            }) => panic!("{MEMO_CYCLE}"),
            Some(_) => {}
            None => return None,
        }
        // Update first, subscribe after: a first computation notifies the memo's subscribers,
        // and the reader must not be among them (it would be queued to run again for nothing).
        // If the update panics, the guard still subscribes the reader, so it hears when the
        // memo's inputs change and the memo can recover.
        let mut subscribe = SubscribeOnUnwind {
            rt: self,
            observer: self.observer.get(),
            source: id,
            armed: true,
        };
        self.update_if_necessary(id);
        subscribe.armed = false;
        drop(subscribe);
        self.track(id);
        match self.graph.borrow().arena.get(id) {
            Some(Node {
                kind: Kind::Memo {
                    value: Some(value), ..
                },
                ..
            }) => Some(Rc::clone(value)),
            Some(_) => panic!("{MEMO_NO_VALUE}"),
            // Disposed by its own function.
            None => None,
        }
    }

    /// Recomputes a memo or runs an effect if a dependency really changed. Returns whether an
    /// effect ran.
    fn update_if_necessary(&self, id: NodeId) -> bool {
        // Only a `Check` pulls its sources. Any other state copies none, so reading an
        // up-to-date memo touches nothing.
        let state = self.graph.borrow().state(id);
        match state {
            Some(State::Check) => self.pull_sources(id),
            Some(_) => {}
            None => return false,
        }
        let is_effect = {
            let mut graph = self.graph.borrow_mut();
            let Some(node) = graph.arena.get_mut(id) else {
                return false;
            };
            match node.state {
                State::Dirty => matches!(node.kind, Kind::Effect { .. }),
                State::Check | State::Clean => {
                    node.state = State::Clean;
                    return false;
                }
            }
        };
        if is_effect {
            self.run_effect(id)
        } else {
            self.recompute_memo(id);
            false
        }
    }

    /// Brings the memos a `Check` reader read up to date, in the order it read them, until one
    /// changed (which marks the reader `Dirty`). They are pulled from a copy taken now, since a
    /// source that recomputes may change this reader's list: the copy is a range at the top of
    /// the graph's `pull` stack, above the ranges of the calls this one runs inside, and is
    /// dropped (on unwind too) when this call ends.
    fn pull_sources(&self, id: NodeId) {
        let (base, end) = {
            let mut graph = self.graph.borrow_mut();
            let graph = &mut *graph;
            let base = graph.pull.len();
            if let Some(node) = graph.arena.get(id) {
                graph.pull.extend(node.sources.iter().map(|edge| edge.node));
            }
            graph.peaks.pull = graph.peaks.pull.max(graph.pull.len());
            (base, graph.pull.len())
        };
        let _drop = PullGuard { rt: self, base };
        for at in base..end {
            // Present: the calls made inside this one only push and drop above `end`.
            let Some(source) = self.graph.borrow().pull.get(at).copied() else {
                break;
            };
            let is_memo = matches!(
                self.graph.borrow().arena.get(source),
                Some(Node {
                    kind: Kind::Memo { .. },
                    ..
                })
            );
            if is_memo {
                self.update_if_necessary(source);
            }
            // A changed memo marks us `Dirty`; the remaining sources need no pulling.
            if self.graph.borrow().state(id) == Some(State::Dirty) {
                break;
            }
        }
    }

    fn recompute_memo(&self, id: NodeId) {
        let (compute, owned) = {
            let mut graph = self.graph.borrow_mut();
            graph.unsubscribe(id);
            let Some(node) = graph.arena.get_mut(id) else {
                return;
            };
            // Clean before computing: a write the function makes to its own input marks it
            // again and is not lost.
            node.state = State::Clean;
            node.owned_gaps = 0;
            let owned = std::mem::take(&mut node.owned);
            let Kind::Memo {
                compute, computing, ..
            } = &mut node.kind
            else {
                return;
            };
            *computing = true;
            (Rc::clone(compute), owned)
        };
        let mut guard = MemoGuard {
            rt: self,
            id,
            started: false,
            finished: false,
        };
        self.dispose_previous_run(id, owned);
        let run_scope = self.new_run_scope(id);
        guard.started = true;
        let new = self.with_context(Some(id), Some(run_scope), || compute());
        self.graph.borrow_mut().trim_reader(id);

        let (old, eq) = match self.graph.borrow().arena.get(id) {
            Some(Node {
                kind: Kind::Memo { value, eq, .. },
                ..
            }) => (value.clone(), *eq),
            // Disposed by its own function.
            _ => return,
        };
        // `eq` is the user's `PartialEq`: called with no borrow held, and still under the guard,
        // so a panicking `eq` leaves the memo dirty rather than clean with the old value.
        let changed = old.as_ref().is_none_or(|old| !eq(&**old, &*new));
        let mut replaced = None;
        if changed {
            let mut graph = self.graph.borrow_mut();
            replaced = match graph.arena.get_mut(id) {
                Some(Node {
                    kind: Kind::Memo { value, .. },
                    ..
                }) => value.replace(new),
                _ => Some(new),
            };
            // Direct subscribers only. Everything further down was already marked and queued
            // by the write that dirtied this memo (writes walk the whole downstream graph), so
            // re-walking from every changed memo would only make a chain quadratic. A memo is
            // dirtied only by such a walk, by its creation (no subscribers yet), or by its own
            // panic, after which it stays dirty until its inputs change, which walks again.
            graph.mark_direct_subscribers(id);
        }
        guard.finished = true;
        drop(guard);
        // User `Drop`s, after the memo is settled.
        drop(replaced);
        drop(old);
    }

    /// Runs an effect now, re-collecting its dependencies. Returns whether it ran.
    pub(crate) fn run_effect(&self, id: NodeId) -> bool {
        let (f, owned) = {
            let mut graph = self.graph.borrow_mut();
            graph.unsubscribe(id);
            let Some(node) = graph.arena.get_mut(id) else {
                return false;
            };
            // Clean before running: a write the effect makes to something it reads queues
            // it for the next round.
            node.state = State::Clean;
            let Kind::Effect { f, .. } = &mut node.kind else {
                return false;
            };
            // `None` means it is running further up the stack; never run it twice at once.
            let Some(f) = f.take() else {
                return false;
            };
            node.owned_gaps = 0;
            (f, std::mem::take(&mut node.owned))
        };
        let mut guard = EffectGuard {
            rt: self,
            id,
            f: Some(f),
            started: false,
        };
        // The previous run's scope: its cleanups run now, then it is freed.
        self.dispose_previous_run(id, owned);
        let run_scope = self.new_run_scope(id);
        guard.started = true;
        if let Some(f) = guard.f.as_mut() {
            self.with_context(Some(id), Some(run_scope), f);
        }
        self.graph.borrow_mut().trim_reader(id);
        drop(guard);
        true
    }

    /// Runs the `on_cleanup` callbacks of `id`'s subtree (children first, later registrations
    /// first), then frees `id` and everything it owns and detaches it from its owner. The
    /// cleanups run before anything is freed, so they can still read the subtree's signals.
    /// Disposing twice does nothing.
    pub(crate) fn dispose(&self, id: NodeId) {
        // An empty scope (a handler's or ticker's call that made nothing, which a ticker's is
        // every frame) has nothing to clean up or walk: freed directly, touching no heap.
        if self.is_empty_scope(id) {
            let freed = {
                let mut graph = self.graph.borrow_mut();
                graph.detach(id);
                graph.arena.remove(id)
            };
            // Outside the borrow, as `DisposeGuard` drops what it frees.
            drop(freed);
            return;
        }
        let Some(mut cleanups) = self.graph.borrow_mut().take_cleanups(id) else {
            return;
        };
        let _free = DisposeGuard { rt: self, id };
        // Untracked and unowned: a cleanup must not subscribe a running effect, and what it
        // creates must not land in the subtree being freed.
        self.with_context(None, None, || {
            // Popped one by one, so a panicking cleanup drops (not runs) the rest.
            while let Some(cleanup) = cleanups.pop() {
                cleanup();
            }
        });
    }

    /// Disposes the run scopes of `id`'s previous run, already taken out of its list, then
    /// gives the emptied list back to `id` (see [`OwnedRoom`]). A panicking cleanup leaves the
    /// scopes after it undisposed, as it leaves the rest of its own scope's cleanups unrun.
    fn dispose_previous_run(&self, id: NodeId, owned: Vec<Option<NodeId>>) {
        let room = OwnedRoom {
            rt: self,
            id,
            owned,
        };
        for child in room.owned.iter().copied().flatten() {
            self.dispose(child);
        }
    }

    /// Runs one flush round: each effect of `batch` (last first) at most once, in creation
    /// order, catching a panic so the others still run. Gives the emptied list back as room.
    fn run_round(
        &self,
        batch: Vec<Queued>,
        report: &mut FlushReport,
        first_panic: &mut Option<crate::unwind::PanicPayload>,
    ) {
        let mut round = RoundGuard {
            rt: self,
            batch,
            current: None,
        };
        while let Some((seq, id)) = round.batch.pop() {
            round.current = Some((seq, id));
            // One panicking effect (or memo it pulls) must not starve the others: catch it,
            // carry on, and re-raise the first one once the flush is done. Unwind safety: every
            // runtime guard has already restored the graph by the time `catch_unwind` returns,
            // and the effect stays as `Runtime::flush` describes.
            match panic::catch_unwind(AssertUnwindSafe(|| self.update_if_necessary(id))) {
                Ok(true) => report.effects_run = report.effects_run.saturating_add(1),
                Ok(false) => {}
                Err(payload) => keep_first_panic(first_panic, payload),
            }
            round.current = None;
        }
        let batch = std::mem::take(&mut round.batch);
        drop(round);
        self.graph.borrow_mut().end_round(batch);
    }

    /// Effects dropped by the flush cap are marked clean, so a later change queues them again.
    fn drop_batch(&self, mut batch: Vec<Queued>) {
        let mut graph = self.graph.borrow_mut();
        for &(_, id) in &batch {
            if let Some(node) = graph.arena.get_mut(id) {
                node.state = State::Clean;
            }
        }
        batch.clear();
        graph.end_round(batch);
    }

    /// Forgets what `id` read, keeping the room of its lists (see [`Graph::unsubscribe`]):
    /// for a [`Tracker`](super::Tracker) about to collect its reads afresh.
    pub(crate) fn forget_sources(&self, id: NodeId) {
        self.graph.borrow_mut().unsubscribe(id);
    }

    /// Bounds the room of `id`'s lists by what its last collection read (see
    /// [`Graph::trim_reader`]): for a [`Tracker`](super::Tracker) that has collected its reads.
    pub(crate) fn trim_sources(&self, id: NodeId) {
        self.graph.borrow_mut().trim_reader(id);
    }

    /// Runs `f` with the given observer and owner, restoring the previous ones afterwards.
    pub(crate) fn with_context<R>(
        &self,
        observer: Option<NodeId>,
        owner: Option<NodeId>,
        f: impl FnOnce() -> R,
    ) -> R {
        let _restore = ContextGuard {
            rt: self,
            observer: self.observer.replace(observer),
            owner: self.owner.replace(owner),
        };
        f()
    }
}

#[cfg(test)]
mod tests;
