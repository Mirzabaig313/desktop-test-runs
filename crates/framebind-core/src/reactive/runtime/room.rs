//! The working lists of the reactive graph and the rule that bounds their room. A write's walk
//! (its stack and the memos it passed), the flush queue and its round, the copies a pull takes
//! and each reader's own lists are emptied after use and keep their room, so a write and the
//! reruns it causes allocate nothing once the lists have their size. [`trim`] shrinks a list
//! that is far bigger than its last use needed.

use framebind_text::hash::FxHashSet;

use super::{Graph, Kind, NodeId, State};

/// The need below which a working list (a reader's sources, the walk stack, the queue) is
/// counted as needing this many entries, and the least room it shrinks to.
pub(super) const MIN_KEPT_ROOM: usize = 32;
/// A working list whose room is more than this many times what its last use needed (counted as
/// at least `MIN_KEPT_ROOM`) shrinks to twice that need (and at least `MIN_KEPT_ROOM`). So one
/// spike (a run that read 10,000 signals) leaves no lasting memory, a use of the same size as
/// the last never reallocates, and a list of up to 128 entries never shrinks, so a quiet frame
/// after a busy one costs nothing. Uses that alternate between a large need and one far
/// smaller shrink and grow the list again each time.
pub(super) const MAX_ROOM_PER_NEED: usize = 4;

/// An effect in the flush queue: its creation order and its id.
pub(super) type Queued = (u64, NodeId);

/// The most entries each of the graph's working lists held since the last flush ended.
#[derive(Default)]
pub(super) struct Peaks {
    pub(super) walk_stack: usize,
    pub(super) walk_visited: usize,
    pub(super) round: usize,
    pub(super) pull: usize,
}

/// The room a working list keeps after a use that needed `need` entries: `None` when what it
/// has is within `MAX_ROOM_PER_NEED` times that need (counted as at least `MIN_KEPT_ROOM`), else
/// what it shrinks to.
pub(super) fn kept_room(room: usize, need: usize) -> Option<usize> {
    let need = need.max(MIN_KEPT_ROOM);
    (room > need.saturating_mul(MAX_ROOM_PER_NEED)).then(|| need.saturating_mul(2))
}

/// Shrinks `list` when its room is far more than its last use needed (see `MAX_ROOM_PER_NEED`).
fn trim<T>(list: &mut Vec<T>, need: usize) {
    if let Some(room) = kept_room(list.capacity(), need) {
        list.shrink_to(room);
    }
}

/// [`trim`] for a set.
fn trim_set(set: &mut FxHashSet<NodeId>, need: usize) {
    if let Some(room) = kept_room(set.capacity(), need) {
        set.shrink_to(room);
    }
}

/// Lists an effect in `pending` unless it is listed already.
pub(super) fn enqueue(pending: &mut Vec<Queued>, queued: &mut bool, seq: u64, id: NodeId) {
    if !*queued {
        *queued = true;
        pending.push((seq, id));
    }
}

impl Graph {
    /// An empty graph whose working lists have room for `MIN_KEPT_ROOM` entries from the start,
    /// so the writes and flushes of an app that never needs more never grow them: their first
    /// growth would land in whichever frame first needed it.
    pub(super) fn with_working_room() -> Graph {
        Graph {
            pending: Vec::with_capacity(MIN_KEPT_ROOM),
            round_room: Vec::with_capacity(MIN_KEPT_ROOM),
            walk_stack: Vec::with_capacity(MIN_KEPT_ROOM),
            walk_visited: FxHashSet::with_capacity_and_hasher(MIN_KEPT_ROOM, Default::default()),
            pull: Vec::with_capacity(MIN_KEPT_ROOM),
            ..Graph::default()
        }
    }

    /// Bounds the room of `id`'s own lists after a run, by what that run needed (see
    /// [`trim`]). A run that panicked is not trimmed: what it grew stays until its next run.
    pub(super) fn trim_reader(&mut self, id: NodeId) {
        let Some(node) = self.arena.get_mut(id) else {
            return;
        };
        let read = node.sources.len();
        trim(&mut node.sources, read);
        if let Some(set) = &mut node.source_set {
            trim_set(set, read);
        }
        let owned = node.owned.len();
        trim(&mut node.owned, owned);
    }

    /// Takes the queue for one flush round: its live, not clean effects in creation order,
    /// last first (the round pops from the end). Every listed effect's `queued` flag is
    /// cleared, so a write during the round lists it again for the next one. The queue keeps
    /// the round's old room.
    pub(super) fn take_round(&mut self) -> Vec<Queued> {
        let mut batch = std::mem::take(&mut self.round_room);
        std::mem::swap(&mut batch, &mut self.pending);
        self.dead_pending = 0;
        self.peaks.round = self.peaks.round.max(batch.len());
        let arena = &mut self.arena;
        // An entry already clean (it ran later in the round that re-queued it) is not work,
        // and must not count as a round or trip the cap; a disposed one is gone.
        batch.retain(|&(_, id)| {
            let Some(node) = arena.get_mut(id) else {
                return false;
            };
            if let Kind::Effect { queued, .. } = &mut node.kind {
                *queued = false;
            }
            node.state != State::Clean
        });
        // `sort_unstable`: the stable sort allocates. Creation orders are unique per effect,
        // and an effect a panic put back may be listed twice: `dedup` keeps one.
        batch.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.0));
        batch.dedup_by_key(|entry| entry.0);
        batch
    }

    /// Gives a round's emptied list back as the room of the next one.
    pub(super) fn end_round(&mut self, mut batch: Vec<Queued>) {
        batch.clear();
        if self.round_room.capacity() == 0 {
            self.round_room = batch;
        }
    }

    /// Bounds the room of the working lists once a flush is done, each by the most it needed
    /// since the previous flush ended (see [`trim`]), and starts counting afresh. The pull's
    /// copies are left while a pull runs (a flush called from a memo's function outside a
    /// flush).
    pub(super) fn trim_working_lists(&mut self) {
        let peaks = std::mem::take(&mut self.peaks);
        trim(&mut self.walk_stack, peaks.walk_stack);
        trim_set(&mut self.walk_visited, peaks.walk_visited);
        let waiting = self.pending.len();
        trim(&mut self.pending, peaks.round.max(waiting));
        trim(&mut self.round_room, peaks.round);
        if self.pull.is_empty() {
            trim(&mut self.pull, peaks.pull);
        } else {
            self.peaks.pull = peaks.pull;
        }
    }

    /// Counts a listed effect that was disposed, and drops such entries once they are most of
    /// the queue, so effects made and disposed between flushes do not pile up in it.
    pub(super) fn forget_pending(&mut self) {
        self.dead_pending += 1;
        if self.pending.len() >= MIN_KEPT_ROOM && self.dead_pending * 2 > self.pending.len() {
            let arena = &self.arena;
            self.pending.retain(|&(_, id)| arena.get(id).is_some());
            self.dead_pending = 0;
        }
    }
}
