//! The working lists of the reactive graph. They are emptied after use but keep their room, so a
//! write and the reruns it causes do not allocate. [`trim`] shrinks a list that is far bigger than
//! its last use needed.

use framebind_text::hash::FxHashSet;

use super::{Graph, Kind, NodeId, State};

/// Smaller needs count as this many entries. Also the least room a list shrinks to.
pub(super) const MIN_KEPT_ROOM: usize = 32;
/// A list with more than this many times the room its last use needed shrinks to twice that need,
/// so a spike leaves no lasting memory.
pub(super) const MAX_ROOM_PER_NEED: usize = 4;

/// Creation order and id of an effect in the flush queue.
pub(super) type Queued = (u64, NodeId);

/// The most entries each working list held since the last flush ended.
#[derive(Default)]
pub(super) struct Peaks {
    pub(super) walk_stack: usize,
    pub(super) walk_visited: usize,
    pub(super) round: usize,
    pub(super) pull: usize,
}

/// The room to shrink to after a use that needed `need` entries, or `None` to keep `room`.
pub(super) fn kept_room(room: usize, need: usize) -> Option<usize> {
    let need = need.max(MIN_KEPT_ROOM);
    (room > need.saturating_mul(MAX_ROOM_PER_NEED)).then(|| need.saturating_mul(2))
}

fn trim<T>(list: &mut Vec<T>, need: usize) {
    if let Some(room) = kept_room(list.capacity(), need) {
        list.shrink_to(room);
    }
}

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
    /// An empty graph with room in its working lists, so that no frame pays for their first growth.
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

    /// Bounds the room of `id`'s own lists by what its last run needed.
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

    /// Takes the queue for one flush round: live effects that are not clean, in reverse creation
    /// order, since the round pops from the end. Clears their `queued` flags, so a write during the
    /// round lists them again.
    pub(super) fn take_round(&mut self) -> Vec<Queued> {
        let mut batch = std::mem::take(&mut self.round_room);
        std::mem::swap(&mut batch, &mut self.pending);
        self.dead_pending = 0;
        self.peaks.round = self.peaks.round.max(batch.len());
        let arena = &mut self.arena;
        // An entry that is already clean ran later in the round that queued it again. It must not
        // count as a round.
        batch.retain(|&(_, id)| {
            let Some(node) = arena.get_mut(id) else {
                return false;
            };
            if let Kind::Effect { queued, .. } = &mut node.kind {
                *queued = false;
            }
            node.state != State::Clean
        });
        // Unstable, since the stable sort allocates. An effect put back by a panic may be listed
        // twice.
        batch.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.0));
        batch.dedup_by_key(|entry| entry.0);
        batch
    }

    /// Keeps a round's emptied list as the room of the next one.
    pub(super) fn end_round(&mut self, mut batch: Vec<Queued>) {
        batch.clear();
        if self.round_room.capacity() == 0 {
            self.round_room = batch;
        }
    }

    /// Bounds the room of the working lists at the end of a flush. `pull` is left alone while a
    /// memo's function that called the flush is still being pulled.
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

    /// Counts a listed effect that was disposed. Drops such entries once they are most of the
    /// queue.
    pub(super) fn forget_pending(&mut self) {
        self.dead_pending += 1;
        if self.pending.len() >= MIN_KEPT_ROOM && self.dead_pending * 2 > self.pending.len() {
            let arena = &self.arena;
            self.pending.retain(|&(_, id)| arena.get(id).is_some());
            self.dead_pending = 0;
        }
    }
}
