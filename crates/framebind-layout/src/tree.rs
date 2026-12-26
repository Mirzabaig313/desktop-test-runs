//! The layout tree: an arena of nodes with generational ids and per-node caches.

use std::fmt;

use crate::flex;
use crate::style::{LayoutFrame, LayoutStyle};

/// A node in a [`LayoutTree`]. Ids are generational: one kept after its node was removed is
/// stale and no longer matches, even when the slot is reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId {
    index: u32,
    generation: u32,
}

/// Measures leaves (text). Returns the content-box `(width, height)`; padding is added by the
/// tree. `max_width` / `max_height` are the space available to the content (`None` = unbounded).
pub trait Measure {
    /// The content-box size of the leaf `node` within the given bounds, in dp. A result that is
    /// negative, NaN or infinite counts as 0.
    ///
    /// Answers are cached per node (up to 16 different bounds) until the node or one of its
    /// descendants is marked dirty, so the same question is not asked twice in a row: call
    /// [`LayoutTree::mark_dirty`] when what a leaf shows changes.
    fn measure(
        &mut self,
        node: NodeId,
        max_width: Option<f32>,
        max_height: Option<f32>,
    ) -> (f32, f32);
}

/// Cache key for a content-size query: the bits of (avail w, avail h, definite w, definite h),
/// `u32::MAX` (a NaN pattern that no real size has) for `None`.
pub(crate) type SizeKey = [u32; 4];

pub(crate) struct Node {
    pub style: LayoutStyle,
    pub measured_leaf: bool,
    pub children: Vec<NodeId>,
    pub parent: Option<NodeId>,
    pub dirty: bool,
    pub frame: LayoutFrame,
    /// Border-box size of the last completed layout; with `!dirty` it means the subtree frames
    /// are still valid.
    pub laid_out: Option<(u32, u32)>,
    /// Memoised content-size queries, at most `flex::MAX_CACHED_SIZES` (the oldest goes first);
    /// cleared whenever the node or a descendant is dirtied.
    pub sizes: Vec<(SizeKey, (f32, f32))>,
    /// The depth at which `sizes` and `laid_out` were computed. With `reach` it tells whether
    /// they still hold at another depth (see `flex::fit_caches`).
    pub cache_depth: usize,
    /// How many levels below this node the computations behind its caches went; one past the
    /// last laid-out level when the depth cap cut the subtree. Reset when the node is dirtied.
    pub reach: usize,
    /// Whether an in-flow descendant has an aspect ratio (see `flex::holds_ratio`); `None`
    /// until asked, and again whenever the node or a descendant is dirtied.
    pub holds_ratio: Option<bool>,
    /// Scratch stamp for `set_children` (see [`LayoutTree::stamps`]); meaningless outside it.
    mark: u32,
}

struct Slot {
    generation: u32,
    node: Option<Node>,
}

/// The nodes and their styles, and the frames of the last [`LayoutTree::compute`].
#[derive(Default)]
pub struct LayoutTree {
    slots: Vec<Slot>,
    free: Vec<u32>,
    /// The last stamp handed out by [`LayoutTree::stamps`].
    pub(crate) stamp: u32,
    /// Whether the current spell of being deeper than [`flex::MAX_DEPTH`] was counted in
    /// `depth_cuts`. A pass with no cut clears it, so the tree counts again the next time it
    /// goes too deep, but not on every pass while it stays there.
    pub(crate) depth_warned: bool,
    /// Spells of being too deep since [`LayoutTree::take_depth_cuts`] last took them.
    pub(crate) depth_cuts: u32,
    /// Work done by `set_children` (child visits and ancestor steps), for complexity tests.
    #[cfg(test)]
    pub(crate) set_children_ops: usize,
    /// Items looked at while breaking wrapping rows into lines, for complexity tests.
    #[cfg(test)]
    pub(crate) line_steps: usize,
}

/// How many nodes it holds.
impl fmt::Debug for LayoutTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayoutTree")
            .field("nodes", &self.node_count())
            .finish_non_exhaustive()
    }
}

impl LayoutTree {
    /// An empty tree.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many times, since the last call, a layout found the tree deeper than its cap
    /// (256 levels) and left the nodes past it out, with zero size: once per
    /// spell of being too deep, not once per pass. The caller reports it (this crate has no
    /// log of its own); taking it resets the count.
    pub fn take_depth_cuts(&mut self) -> u32 {
        std::mem::take(&mut self.depth_cuts)
    }

    /// Adds a node with no parent. A `measured_leaf` is sized by the [`Measure`] passed to
    /// [`LayoutTree::compute`] rather than by its children. The style is cleaned first, as
    /// [`LayoutStyle`] describes (negative and non-finite lengths become 0, lengths over
    /// [`MAX_DP`](crate::MAX_DP) become `MAX_DP`).
    pub fn new_node(&mut self, style: LayoutStyle, measured_leaf: bool) -> NodeId {
        let node = Node {
            style: flex::sanitize_style(style),
            measured_leaf,
            children: Vec::new(),
            parent: None,
            dirty: true,
            frame: LayoutFrame::default(),
            laid_out: None,
            sizes: Vec::new(),
            cache_depth: 0,
            reach: 0,
            holds_ratio: None,
            mark: 0,
        };
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.node = Some(node);
            NodeId {
                index,
                generation: slot.generation,
            }
        } else {
            let index = self.slots.len() as u32;
            self.slots.push(Slot {
                generation: 0,
                node: Some(node),
            });
            NodeId {
                index,
                generation: 0,
            }
        }
    }

    /// Number of live nodes. It counts by scanning every slot the tree ever used.
    pub fn node_count(&self) -> usize {
        self.slots.iter().filter(|s| s.node.is_some()).count()
    }

    /// Whether `n` is a live node (not removed, not stale).
    pub fn contains(&self, n: NodeId) -> bool {
        self.node(n).is_some()
    }

    /// Replaces the node's style (cleaned as in [`LayoutTree::new_node`]) and marks it dirty;
    /// does nothing for a stale id.
    pub fn set_style(&mut self, n: NodeId, s: LayoutStyle) {
        if let Some(node) = self.node_mut(n) {
            node.style = flex::sanitize_style(s);
            self.mark_dirty(n);
        }
    }

    /// Marks `n` and its ancestors dirty (for example because its text changed).
    pub fn mark_dirty(&mut self, n: NodeId) {
        let mut cur = Some(n);
        let mut steps = 0usize;
        while let Some(id) = cur {
            let Some(node) = self.node_mut(id) else { break };
            node.dirty = true;
            node.sizes.clear();
            node.reach = 0;
            node.holds_ratio = None;
            cur = node.parent;
            steps += 1;
            if steps > self.slots.len() {
                break; // cannot happen (cycles are refused); belt and braces
            }
        }
    }

    /// Replaces the children of `n`. Stale ids, duplicates, `n` itself and ancestors of `n` are
    /// ignored. A child that had another parent is moved. Dropped children stay alive, detached.
    ///
    /// O(k + depth + the sibling counts of the moved children's old parents): node marks
    /// replace `contains`, and `n`'s ancestor chain is walked once, not once per child.
    pub fn set_children(&mut self, n: NodeId, children: &[NodeId]) {
        if !self.contains(n) {
            return;
        }
        // One `mark` field serves three sequential phases, each with its own fresh stamp; a
        // node is never both an ancestor of `n` and a kept child, so the first two cannot clash.
        let ancestor = self.stamps();
        let kept = ancestor + 1;
        let moved_from = ancestor + 2;
        let mut cur = Some(n);
        let mut steps = 0usize;
        while let Some(id) = cur {
            let Some(node) = self.node_mut(id) else { break };
            node.mark = ancestor;
            cur = node.parent;
            self.count_op();
            steps += 1;
            if steps > self.slots.len() {
                break; // cannot happen (cycles are refused); belt and braces
            }
        }
        let mut next: Vec<NodeId> = Vec::with_capacity(children.len());
        for &c in children {
            self.count_op();
            if let Some(node) = self.node_mut(c)
                && node.mark != ancestor
                && node.mark != kept
            {
                node.mark = kept;
                next.push(c);
            }
        }
        let old = std::mem::take(&mut self.node_mut(n).expect("checked above").children);
        for o in old {
            self.count_op();
            if let Some(node) = self.node_mut(o)
                && node.mark != kept
            {
                node.parent = None;
            }
        }
        // The kept-child marks are not needed past this point.
        let mut old_parents = Vec::new();
        for &c in &next {
            self.count_op();
            let Some(node) = self.node_mut(c) else {
                continue;
            };
            let prev = node.parent.replace(n);
            if let Some(p) = prev
                && p != n
                && let Some(pn) = self.node_mut(p)
                && pn.mark != moved_from
            {
                pn.mark = moved_from;
                old_parents.push(p);
            }
        }
        // Each old parent once: keep the children that still name it as their parent.
        for p in old_parents {
            let Some(pn) = self.node_mut(p) else { continue };
            let mut kids = std::mem::take(&mut pn.children);
            #[cfg(test)]
            {
                self.set_children_ops += kids.len();
            }
            kids.retain(|&k| self.node(k).is_some_and(|x| x.parent == Some(p)));
            self.node_mut(p).expect("checked above").children = kids;
            self.mark_dirty(p);
        }
        self.node_mut(n).expect("checked above").children = next;
        self.mark_dirty(n);
    }

    /// Three consecutive stamps no node holds yet; returns the first. Before the counter
    /// would wrap, every mark is reset, so an old mark never matches a new stamp.
    fn stamps(&mut self) -> u32 {
        if self.stamp > u32::MAX - 3 {
            for node in self.slots.iter_mut().filter_map(|s| s.node.as_mut()) {
                node.mark = 0;
            }
            self.stamp = 0;
        }
        let first = self.stamp + 1;
        self.stamp += 3;
        first
    }

    #[inline]
    fn count_op(&mut self) {
        #[cfg(test)]
        {
            self.set_children_ops += 1;
        }
    }

    /// Removes `n` and its subtree. Ids of removed nodes become stale.
    pub fn remove(&mut self, n: NodeId) {
        let Some(node) = self.node(n) else { return };
        if let Some(p) = node.parent {
            // Searched from the end: subtrees are usually removed last child first.
            if let Some(pn) = self.node_mut(p)
                && let Some(i) = pn.children.iter().rposition(|k| *k == n)
            {
                pn.children.remove(i);
            }
            self.mark_dirty(p);
        }
        let mut stack = vec![n];
        while let Some(id) = stack.pop() {
            let slot = &mut self.slots[id.index as usize];
            if slot.generation != id.generation {
                continue;
            }
            if let Some(node) = slot.node.take() {
                stack.extend(node.children);
                slot.generation = slot.generation.wrapping_add(1);
                self.free.push(id.index);
            }
        }
    }

    /// Lays out the subtree under `root` within `available` (width, height) dp, measuring
    /// leaves with `m`. Clean subtrees keep their frames. Does nothing for a stale root.
    pub fn compute(&mut self, root: NodeId, available: (f32, f32), m: &mut dyn Measure) {
        if self.contains(root) {
            flex::layout_root(self, root, available, m);
        }
    }

    /// The node's box relative to its parent's border box, from the last [`LayoutTree::compute`]
    /// that reached it; zero for stale ids and for nodes no layout has reached. A node detached
    /// from its parent keeps the frame it last had until it is laid out again.
    pub fn frame(&self, n: NodeId) -> LayoutFrame {
        self.node(n).map(|x| x.frame).unwrap_or_default()
    }

    pub(crate) fn node(&self, id: NodeId) -> Option<&Node> {
        let slot = self.slots.get(id.index as usize)?;
        if slot.generation == id.generation {
            slot.node.as_ref()
        } else {
            None
        }
    }

    pub(crate) fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation == id.generation {
            slot.node.as_mut()
        } else {
            None
        }
    }
}
