//! The arena behind every reactive handle, and the flush loop.
//!
//! Signals, memos, effects and scopes are [`Node`]s in one generational arena. Every effect and
//! memo run gets a fresh scope that owns what the run creates, so the current owner is always a
//! scope.
//!
//! Propagation is push-pull. A write marks direct dependants `Dirty` and everything below them at
//! least `Check`, and queues every effect it reaches. A flush brings the memos of a queued effect
//! up to date first and runs the effect only if something it read has changed.
//!
//! No `RefCell` borrow may be held while user code runs: effect and memo functions, `with` and
//! `update` closures, `PartialEq`, and `Drop` of values and closures.
//!
//! Every edge knows its place in the list at its other end, so unlinking needs no search and
//! removal stays linear in what is removed.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use framebind_text::hash::FxHashSet;

use crate::blocks::Blocks;
use crate::unwind::keep_first_panic;
use room::{Peaks, Queued, enqueue};

mod inherited;
mod room;

pub use inherited::inherited;
pub(crate) use inherited::provide_to;

/// Rounds a [`Runtime::flush`] runs before it gives up on effects that keep scheduling each other.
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

/// Child lists shorter than this are never compacted.
const COMPACT_MIN: usize = 32;
/// Up to this many sources, `subscribe` finds a duplicate read by scanning. Past it, by a set.
const SOURCE_SCAN_MAX: usize = 16;

/// A stored value. An `Rc`, so that a reader can hold it while no runtime borrow is held.
pub(crate) type Value = Rc<dyn Any>;

thread_local! {
    /// The entered runtimes, innermost last.
    static CURRENT: RefCell<Vec<Rc<RuntimeInner>>> = const { RefCell::new(Vec::new()) };
}

#[cfg(debug_assertions)]
thread_local! {
    /// The `what` of the running [`read_only`].
    static READ_ONLY: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Runs `f`, which may read signals and memos but must not write or create anything reactive. Debug
/// builds panic if it does, naming `what`.
pub(crate) fn read_only<R>(what: &'static str, f: impl FnOnce() -> R) -> R {
    #[cfg(debug_assertions)]
    {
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

#[cfg(debug_assertions)]
fn assert_writable() {
    if let Some(what) = READ_ONLY.with(Cell::get) {
        panic!(
            "{what} created a signal, memo, effect or scope, registered a cleanup, or set a \
             signal: it may only read them"
        );
    }
}

/// Never 0, which is the id of a dropped runtime's emptied arena. Unique across threads.
static NEXT_RUNTIME: AtomicU32 = AtomicU32::new(1);

/// `fn() -> T` keeps a handle `Copy` whatever `T` is, and `*const ()` makes it `!Send` and `!Sync`.
pub(crate) type HandleMarker<T> = std::marker::PhantomData<(fn() -> T, *const ())>;

/// A generational arena id. Freeing a slot raises its generation, so old ids are dead. `runtime`
/// names the runtime whose arena it is in.
#[derive(Clone, Copy, Debug, Eq, Hash)]
#[cfg_attr(not(test), derive(PartialEq))]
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
    /// Node id comparisons made on this thread.
    static NODE_COMPARES: Cell<usize> = const { Cell::new(0) };
}

/// The derived comparison, counted. Every list search compares ids, so the complexity tests notice
/// one whatever its form.
#[cfg(test)]
impl PartialEq for NodeId {
    fn eq(&self, other: &Self) -> bool {
        // `try_with`: destructors at thread exit compare ids too.
        let _ = NODE_COMPARES.try_with(|c| c.set(c.get() + 1));
        (self.index, self.generation, self.runtime)
            == (other.index, other.generation, other.runtime)
    }
}

/// How up to date a memo or effect is. Marking only ever raises it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Clean,
    /// A memo upstream may have changed. Pull it before deciding.
    Check,
    /// A direct dependency changed.
    Dirty,
}

pub(crate) enum Kind {
    Scope {
        cleanups: Vec<Box<dyn FnOnce()>>,
        /// One call of a handler or ticker (see `CallScopes`).
        call: bool,
        /// The values [`inherited`] finds here, at most one per type. A boxed slice keeps the node
        /// small and needs no heap block while empty.
        provided: Box<[Rc<dyn Any>]>,
    },
    Signal {
        /// `None` while `update` has the value out.
        value: Option<Value>,
    },
    Memo {
        value: Option<Value>,
        compute: Rc<dyn Fn() -> Value>,
        eq: fn(&dyn Any, &dyn Any) -> bool,
        computing: bool,
    },
    Effect {
        /// `None` while the effect runs.
        f: Option<Box<dyn FnMut()>>,
        /// Creation order, in which the effects of a flush round run.
        seq: u64,
        /// Listed in `Graph::pending`.
        queued: bool,
    },
}

impl Kind {
    /// An empty scope. `call` marks one call of a handler or ticker.
    pub(crate) fn scope(call: bool) -> Kind {
        Kind::Scope {
            cleanups: Vec::new(),
            call,
            provided: Box::default(),
        }
    }
}

/// One end of a dependency edge: the node at the other end, and this edge's index in that node's
/// list.
#[derive(Clone, Copy, Debug)]
struct Edge {
    node: NodeId,
    at: u32,
}

struct Node {
    kind: Kind,
    state: State,
    owner: Option<NodeId>,
    /// Index in the owner's `owned`.
    owner_slot: u32,
    /// Nodes disposed together with this one, in creation order. A child disposed on its own leaves
    /// a `None`, since cleanups run by that order. Compacted once the gaps are most of it.
    owned: Vec<Option<NodeId>>,
    /// The `None`s in `owned`.
    owned_gaps: u32,
    /// What this memo or effect read in its last run, in reading order. `at` is the index in the
    /// source's `subscribers`. A source freed meanwhile stays listed until the next run.
    sources: Vec<Edge>,
    /// The ids in `sources`, once a run has read more than `SOURCE_SCAN_MAX` of them. Boxed, since
    /// few do.
    source_set: Option<Box<FxHashSet<NodeId>>>,
    /// The memos and effects that read this node in their last run, in no particular order. `at` is
    /// the index in the reader's `sources`.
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

/// A list position. Lists never outgrow the arena, whose indices are `u32`.
fn position(len: usize) -> u32 {
    u32::try_from(len).expect("framebind-core: more than u32::MAX entries in one list")
}

/// Puts `value` in a signal's slot, in the old value's box when nothing else holds it. The slot is
/// empty during the signal's own `update`: `value` then wins over the update's result.
///
/// Returns what is left to drop: the old value or its box.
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
    slots: Blocks<Slot>,
    free: Vec<u32>,
    runtime: u32,
}

impl Arena {
    fn insert(&mut self, node: Node) -> NodeId {
        if let Some(index) = self.free.pop() {
            let slot = (self.slots.get_mut(index as usize)).expect("a freed slot stays");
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

    fn slot_mut(&mut self, id: NodeId) -> Option<&mut Slot> {
        self.slots
            .get_mut(id.index as usize)
            .filter(|slot| slot.generation == id.generation && id.runtime == self.runtime)
    }

    fn get(&self, id: NodeId) -> Option<&Node> {
        self.slot(id).and_then(|slot| slot.node.as_ref())
    }

    fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.slot_mut(id).and_then(|slot| slot.node.as_mut())
    }

    fn remove(&mut self, id: NodeId) -> Option<Node> {
        let slot = self.slot_mut(id)?;
        let node = slot.node.take()?;
        // A slot whose generation would wrap is retired, so an old handle can never match it.
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
            self.free.push(id.index);
        }
        Some(node)
    }
}

/// The reactive state behind the `RefCell`. The working lists keep their room between uses, see
/// `room.rs`.
#[derive(Default)]
struct Graph {
    arena: Arena,
    /// Effects waiting for the next flush round. A disposed one may stay listed until a round or a
    /// compaction drops it.
    pending: Vec<Queued>,
    /// Disposed effects in `pending`.
    dead_pending: usize,
    /// The emptied list of the last round, reused by the next.
    round_room: Vec<Queued>,
    walk_stack: Vec<(NodeId, State)>,
    walk_visited: FxHashSet<NodeId>,
    /// Copies of the sources of the `Check` readers being pulled, one range per nested call.
    pull: Vec<NodeId>,
    peaks: Peaks,
    next_seq: u64,
    /// Nodes visited by marking.
    #[cfg(test)]
    mark_visits: usize,
    /// Edge and child-list entries moved while unlinking.
    #[cfg(test)]
    edge_visits: usize,
    /// Comparisons made by `subscribe`'s duplicate check.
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

    /// Marks `id`'s direct subscribers `Dirty` and everything below a marked memo at least `Check`,
    /// and queues every effect reached.
    ///
    /// The walk does not stop at a memo that is already marked. The flush cap and panics can leave
    /// dirty memos above clean, unqueued effects, which would then miss the change.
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
                // Queued even when already marked: the cap or a panic may have dropped it from the
                // queue.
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

    /// Marks `id`'s direct subscribers `Dirty` and queues the effects among them.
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

    /// Records that `observer` read `source`, once per run.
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
                    let mut set: FxHashSet<NodeId> =
                        node.sources.iter().map(|edge| edge.node).collect();
                    set.insert(source);
                    node.source_set = Some(Box::new(set));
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

    /// Removes `observer` from the subscribers of `edge.node`. Swaps the last subscriber into the
    /// gap and updates its back-index.
    fn unlink(&mut self, observer: NodeId, edge: Edge) {
        let Some(source) = self.arena.get_mut(edge.node) else {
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

    /// Forgets what `id` read, so that its next run subscribes afresh. The lists keep their room.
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
            self.unlink(id, edge);
        }
        if let Some(node) = self.arena.get_mut(id) {
            node.sources.clear();
            if let Some(set) = &mut node.source_set {
                set.clear();
            }
        }
    }

    /// Appends `child` to `owner`'s children and returns its index there.
    fn adopt(&mut self, owner: NodeId, child: NodeId) -> u32 {
        match self.arena.get_mut(owner) {
            Some(owner) => {
                owner.owned.push(Some(child));
                position(owner.owned.len() - 1)
            }
            None => 0,
        }
    }

    /// Takes `id` out of its owner's children. Leaves a gap, which keeps the others' order, and
    /// compacts the list once the gaps are most of it.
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
        // The children of a previous run left the list before they are disposed, and their places
        // may hold new children by now.
        if parent.owned.get(slot) != Some(&Some(id)) {
            return;
        }
        if slot + 1 == parent.owned.len() {
            // Popped, so that a call scope made and freed each frame leaves the list as it was.
            parent.owned.pop();
            while parent.owned.last() == Some(&None) {
                parent.owned.pop();
                parent.owned_gaps -= 1;
            }
            return;
        }
        parent.owned[slot] = None;
        parent.owned_gaps += 1;
        if parent.owned.len() >= COMPACT_MIN && parent.owned_gaps as usize * 2 > parent.owned.len()
        {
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

    /// Takes the cleanups out of every scope in `root`'s subtree, parents before children and in
    /// registration order. `None` when `root` is already freed.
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
            stack.extend(node.owned.iter().rev().flatten());
        }
        Some(cleanups)
    }

    /// Frees `root` and everything it owns. The caller drops `garbage` once the borrow is released,
    /// since `Drop` is user code.
    ///
    /// Readers of a freed node keep a dead entry until their next run.
    fn remove_tree(&mut self, root: NodeId, garbage: &mut Vec<Kind>) {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.arena.remove(id) else {
                continue;
            };
            for &edge in &node.sources {
                self.unlink(id, edge);
            }
            if let Kind::Effect { queued: true, .. } = node.kind {
                self.forget_pending();
            }
            stack.extend(node.owned.into_iter().flatten());
            garbage.push(node.kind);
        }
    }
}

pub(crate) struct RuntimeInner {
    id: u32,
    graph: RefCell<Graph>,
    /// The memo or effect whose reads are being recorded.
    observer: Cell<Option<NodeId>>,
    /// The scope that owns nodes created now.
    owner: Cell<Option<NodeId>>,
    flushing: Cell<bool>,
    /// Per-runtime services outside the graph and the values of [`app_local`], at most one per
    /// type.
    extensions: RefCell<Vec<Rc<dyn Any>>>,
    /// Set while the runtime drops `extensions`.
    tearing_down: Cell<bool>,
}

/// What one [`Runtime::flush`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FlushReport {
    /// Effects that ran. One whose memos turned out unchanged is not counted.
    pub effects_run: u32,
    /// The flush gave up after 32 rounds of effects scheduling each other and dropped the rest.
    pub capped: bool,
}

/// Owns the reactive arena. One per app, on the UI thread only. Several may exist on one thread,
/// and each handle works only while the runtime that made it is current.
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
    /// Creates an empty runtime.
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

    /// Makes this runtime current on this thread while `f` runs.
    ///
    /// Calls may nest. Entering another runtime inside `f` makes that one current until its `enter`
    /// returns.
    pub fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let entered_here = CURRENT.with(|current| {
            let mut current = current.borrow_mut();
            if current.last().is_some_and(|rt| Rc::ptr_eq(rt, &self.inner)) {
                return false;
            }
            current.push(Rc::clone(&self.inner));
            true
        });
        // `then_some` would build the guard and leave on its drop even when nothing was entered.
        let _leave = if entered_here { Some(LeaveGuard) } else { None };
        f()
    }

    /// Runs the queued effects in rounds, each effect at most once per round and in creation order.
    /// Writes made during a round queue the next one. After 32 rounds the rest is dropped and the
    /// report says `capped`.
    ///
    /// Does nothing when called from inside a running flush.
    ///
    /// # Panics
    ///
    /// When an effect, or a memo pulled for it, panics. The other effects still run, then the first
    /// panic is raised again and later ones are dropped. The effect stays subscribed to what it
    /// read before the panic and runs again when that changes. The memo recomputes on its next
    /// read.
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
        // Raised after `FlushGuard` has dropped, so the runtime is fully restored.
        if let Some(payload) = first_panic {
            panic::resume_unwind(payload);
        }
        report
    }

    #[cfg(test)]
    pub(crate) fn mark_visits(&self) -> usize {
        self.inner.graph.borrow().mark_visits
    }

    /// List entries inspected (as node id comparisons on this thread) and moved so far.
    #[cfg(test)]
    pub(crate) fn edge_visits(&self) -> usize {
        self.inner.graph.borrow().edge_visits + NODE_COMPARES.with(Cell::get)
    }

    #[cfg(test)]
    pub(crate) fn subscribe_compares(&self) -> usize {
        self.inner.graph.borrow().subscribe_compares
    }

    /// The longest list of owned children of any live node, gaps included.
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

    /// The largest room of any live node's source list and of any source set.
    #[cfg(test)]
    pub(crate) fn largest_reader_room(&self) -> (usize, usize) {
        let graph = self.inner.graph.borrow();
        let nodes = || graph.arena.slots.iter().filter_map(|s| s.node.as_ref());
        let sources = nodes().map(|n| n.sources.capacity()).max().unwrap_or(0);
        let sets = nodes()
            .filter_map(|n| n.source_set.as_ref().map(|set| set.capacity()))
            .max()
            .unwrap_or(0);
        (sources, sets)
    }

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

    #[cfg(test)]
    pub(crate) fn pull_len(&self) -> usize {
        self.inner.graph.borrow().pull.len()
    }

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

    /// Entries in the flush queue, disposed effects included.
    #[cfg(test)]
    pub(crate) fn queue_len(&self) -> usize {
        self.inner.graph.borrow().pending.len()
    }

    #[cfg(test)]
    pub(crate) fn slot_count(&self) -> usize {
        self.inner.graph.borrow().arena.slots.len()
    }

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
    /// Frees the contents while this runtime is current and not borrowed, so a stored value's
    /// `Drop` may call the reactive API and finds every handle dead. Pending `on_cleanup` callbacks
    /// are dropped without running.
    fn drop(&mut self) {
        // `try_`: at thread exit the thread-local may be gone.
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
        // After the graph and while still current: an extension may hold user closures.
        let extensions = self
            .inner
            .extensions
            .try_borrow_mut()
            .map(|mut extensions| std::mem::take(&mut *extensions))
            .ok();
        drop(extensions);
    }
}

struct LeaveGuard;

impl Drop for LeaveGuard {
    fn drop(&mut self) {
        // Moved out before it drops, so the thread-local is not borrowed during the drop. `try_`:
        // never panic while unwinding or at thread exit.
        let left = CURRENT
            .try_with(|current| current.try_borrow_mut().ok().and_then(|mut c| c.pop()))
            .ok()
            .flatten();
        drop(left);
    }
}

/// Puts a round's remaining effects back in the queue if a panic escapes `catch_unwind`.
struct RoundGuard<'a> {
    rt: &'a RuntimeInner,
    /// Last effect first.
    batch: Vec<Queued>,
    current: Option<Queued>,
}

impl Drop for RoundGuard<'_> {
    fn drop(&mut self) {
        if self.batch.is_empty() && self.current.is_none() {
            return;
        }
        // `try_`: never panic while unwinding.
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

/// Runs `f` without subscribing the running effect or memo to what it reads.
///
/// # Panics
///
/// Outside [`Runtime::enter`].
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    with_runtime(|rt| rt.with_context(None, rt.owner.get(), f))
}

/// Calls `f` with the current runtime, which must be the one that made `id`.
///
/// # Panics
///
/// Outside [`Runtime::enter`], or when `id` was made by another runtime.
pub(crate) fn with_runtime_of<R>(id: NodeId, f: impl FnOnce(&RuntimeInner) -> R) -> R {
    with_runtime(|rt| {
        if id.runtime != rt.id {
            panic!("{FOREIGN_HANDLE}");
        }
        f(rt)
    })
}

/// Calls `f` with the current runtime if it made `id`. Returns `None` in another runtime, outside
/// [`Runtime::enter`] and during thread teardown, where `Drop` code must not panic.
pub(crate) fn try_with_runtime_of<R>(id: NodeId, f: impl FnOnce(&RuntimeInner) -> R) -> Option<R> {
    let rt = CURRENT
        .try_with(|current| current.try_borrow().ok().and_then(|c| c.last().cloned()))
        .ok()
        .flatten()?;
    (rt.id == id.runtime).then(|| f(&rt))
}

/// The current runtime's id, for handles kept outside the arena.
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

/// A clone of the `Rc`, so the thread-local is not borrowed while user code runs. Inlined, as every
/// signal read comes through here.
#[inline]
fn current_runtime() -> Rc<RuntimeInner> {
    let rt = CURRENT.with(|current| current.borrow().last().cloned());
    rt.expect(OUTSIDE_ENTER)
}

/// Makes a scope the owner, with no observer. Dropping it restores the previous context.
#[must_use = "dropping it leaves the scope"]
pub(crate) struct EnteredScope {
    rt: Rc<RuntimeInner>,
    observer: Option<NodeId>,
    owner: Option<NodeId>,
}

impl EnteredScope {
    /// # Panics
    ///
    /// Outside [`Runtime::enter`], when `id` was made by another runtime, or with the message
    /// `disposed` when the scope is gone.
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

/// The current runtime's extension of type `T`, made with `T::default()` on first use. The runtime
/// drops it after its graph.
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

/// The current app's value of type `T`, made with `T::default()` on first use and kept until the
/// app's runtime drops. For state that a free function must find without a handle, such as a
/// widget's `show_*`. Two apps on one thread each get their own value.
///
/// - **Key it with a private type.** The type is the key. Wrap the state in a type of your own
///   crate (`struct MyHosts(RefCell<Vec<..>>)`), never a shared type such as `String`, which
///   another crate may pick too.
/// - **`Default` runs untracked and with no owner.** A signal or scope it makes lives as long as
///   the app. It may call `app_local` for another type, but a cycle back to its own type recurses
///   until the stack overflows. If it panics, nothing is stored.
/// - **Do not hold a `RefCell` borrow of it across user code.**
/// - **Teardown.** The value drops after every signal, memo, effect and scope of the app, while the
///   runtime is current: its `Drop` may call the reactive API and finds every handle dead. Keep a
///   `Weak` in long-lived closures, or call `app_local` again. A strong clone there delays the drop
///   until no runtime may be current.
/// - **Keep no keys or secrets here.** [`wipe_sensitive`](crate::wipe_sensitive) reaches neither an
///   app-local value nor the app's signals. Keep a handle to a store that your lock clears, and
///   secret text in a `Signal` of an [`EditBuffer::new_secret`](crate::EditBuffer::new_secret) that
///   the lock replaces with a new one.
///
/// Only the first read of a type allocates. The value stays on the UI thread:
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
/// The same code with a `Clone` bound compiles:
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
/// Outside [`Runtime::enter`], and when called from the `Drop` of an app-local value during
/// teardown.
pub fn app_local<T: Default + 'static>() -> Rc<T> {
    with_runtime(|rt| {
        // A value made now would drop after the runtime is left.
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

/// Puts a signal's value back if the `update` closure panics.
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

/// Clears a memo's `computing` flag when its function returns or panics. A panic also leaves the
/// memo `Dirty`, so the next read computes it again.
///
/// If a cleanup of the previous run panicked, the memo has already forgotten its sources, and no
/// write would reach its readers. The guard then marks everything below the memo, as a write would.
struct MemoGuard<'a> {
    rt: &'a RuntimeInner,
    id: NodeId,
    /// Whether the function was called.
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

/// Subscribes a memo's reader if updating the memo panics, so the reader hears when the memo's
/// inputs change.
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

/// Puts an effect's function back after it ran or panicked, or drops it if the effect was disposed
/// meanwhile.
///
/// If a cleanup of the previous run panicked, the effect has already forgotten its sources, and no
/// write would reach it. The guard then queues it again.
struct EffectGuard<'a> {
    rt: &'a RuntimeInner,
    id: NodeId,
    f: Option<Box<dyn FnMut()>>,
    /// Whether the function was called.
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

/// Drops one call's range of `Graph::pull`, also when a pulled memo panics.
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

/// Gives a reader's emptied list of run scopes back to it, so its next run does not allocate.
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
        // Only into an empty list: the node may hold children made meanwhile.
        if let Some(node) = graph.arena.get_mut(self.id)
            && node.owned.capacity() == 0
        {
            node.owned = owned;
        }
    }
}

/// Frees a subtree after its cleanups ran, also when one panics.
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
        // Includes cleanups registered while the cleanups ran. They drop without running.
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

    /// Adds a node owned by `owner`, or a root for `None`.
    ///
    /// When `owner` was already disposed, the node is freed at once and the returned id is dead:
    /// nothing may outlive the owner that created it.
    ///
    /// # Panics
    ///
    /// In debug builds, under [`read_only`].
    pub(crate) fn create(&self, kind: Kind, owner: Option<NodeId>) -> NodeId {
        #[cfg(debug_assertions)]
        assert_writable();
        self.insert(kind, owner)
    }

    /// [`RuntimeInner::create`] without the [`read_only`] check, for a memo's run scope.
    fn insert(&self, kind: Kind, owner: Option<NodeId>) -> NodeId {
        let state = match kind {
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

    /// Registers `f` on the current owner, or drops it when there is none.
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

    /// Whether `id` is a live scope with no children, cleanups or provided values.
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

    /// The current owner, or the scope one level above it when that is a call scope.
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

    /// Whether the running effect or memo has read a node owned by a descendant of `scope`, which
    /// may be disposed while `scope` lives on. Nodes it made itself, or that its own owner made, do
    /// not count.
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

    #[cfg(test)]
    pub(crate) fn source_count(&self, id: NodeId) -> usize {
        self.graph
            .borrow()
            .arena
            .get(id)
            .map_or(0, |node| node.sources.len())
    }

    pub(crate) fn current_scope(&self) -> Option<NodeId> {
        self.owner.get().filter(|&owner| self.is_alive(owner))
    }

    /// The scope that owns one effect or memo run. Allowed under [`read_only`], where a memo's
    /// first read runs it.
    fn new_run_scope(&self, runner: NodeId) -> NodeId {
        self.insert(Kind::scope(false), Some(runner))
    }

    pub(crate) fn track(&self, source: NodeId) {
        let Some(observer) = self.observer.get() else {
            return;
        };
        self.graph.borrow_mut().subscribe(observer, source);
    }

    /// The signal's value, or `None` once it was disposed.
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

    /// Replaces the signal's value. Returns `value` when the signal was disposed, for the caller to
    /// drop outside the borrow.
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

    /// Changes the signal's value in place. Returns `None` without calling `f` once it was
    /// disposed.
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
            // A `with` further up the stack still holds the value. The guard puts it back.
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

    /// Puts a value back into a signal's empty slot. Returns it when the signal was disposed or set
    /// meanwhile, for the caller to drop outside the borrow.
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

    /// Brings the memo up to date, subscribes the observer and returns the value. `None` when the
    /// memo was disposed, possibly by its own function.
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
        // Subscribed after the update: a first computation notifies the memo's subscribers, which
        // would queue the reader for nothing.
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
            None => None,
        }
    }

    /// Recomputes a memo or runs an effect if a dependency changed. Returns whether an effect ran.
    fn update_if_necessary(&self, id: NodeId) -> bool {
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

    /// Brings the memos a `Check` reader read up to date, in reading order, until one of them
    /// changed and so marked the reader `Dirty`. Works on a copy in `Graph::pull`, since a source
    /// that recomputes may change the reader's list.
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
            // Clean before computing, so that a write by the function to its own input is not lost.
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
            _ => return,
        };
        // The user's `PartialEq`: no borrow is held, and the guard leaves the memo dirty if it
        // panics.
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
            // The write that dirtied this memo already marked and queued everything further down.
            // Walking it again from every changed memo would make a chain quadratic.
            graph.mark_direct_subscribers(id);
        }
        guard.finished = true;
        drop(guard);
        // Their `Drop` is user code.
        drop(replaced);
        drop(old);
    }

    /// Runs an effect and collects its dependencies afresh. Returns whether it ran.
    pub(crate) fn run_effect(&self, id: NodeId) -> bool {
        let (f, owned) = {
            let mut graph = self.graph.borrow_mut();
            graph.unsubscribe(id);
            let Some(node) = graph.arena.get_mut(id) else {
                return false;
            };
            // Clean before running, so that a write to something it reads queues it again.
            node.state = State::Clean;
            let Kind::Effect { f, .. } = &mut node.kind else {
                return false;
            };
            // `None`: it is already running further up the stack.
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
    /// first), then frees it. The cleanups can still read the subtree's signals.
    pub(crate) fn dispose(&self, id: NodeId) {
        // The common case for a handler's or ticker's call. Allocates nothing.
        if self.is_empty_scope(id) {
            let freed = {
                let mut graph = self.graph.borrow_mut();
                graph.detach(id);
                graph.arena.remove(id)
            };
            drop(freed);
            return;
        }
        let Some(mut cleanups) = self.graph.borrow_mut().take_cleanups(id) else {
            return;
        };
        let _free = DisposeGuard { rt: self, id };
        // Untracked and unowned: what a cleanup creates must not land in the subtree being freed.
        self.with_context(None, None, || {
            // Popped one by one, so a panicking cleanup drops the rest without running them.
            while let Some(cleanup) = cleanups.pop() {
                cleanup();
            }
        });
    }

    /// Disposes the run scopes of `id`'s previous run. A panicking cleanup leaves the scopes after
    /// it undisposed.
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

    /// Runs one flush round. `batch` has its last effect first.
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
            // Unwind safety: the guards have restored the graph by the time `catch_unwind` returns.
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

    /// Marks effects dropped by the flush cap clean, so a later change queues them again.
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

    /// Forgets what `id` read, for a [`Tracker`](super::Tracker) about to collect again.
    pub(crate) fn forget_sources(&self, id: NodeId) {
        self.graph.borrow_mut().unsubscribe(id);
    }

    /// Bounds the room of `id`'s lists once a [`Tracker`](super::Tracker) has collected its reads.
    pub(crate) fn trim_sources(&self, id: NodeId) {
        self.graph.borrow_mut().trim_reader(id);
    }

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
