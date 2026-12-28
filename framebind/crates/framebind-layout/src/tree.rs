//! The layout tree: an arena of nodes with generational ids and per-node caches.

use std::fmt;

use crate::flex;
use crate::style::{LayoutFrame, LayoutStyle};

/// A node in a [`LayoutTree`]. The id of a removed node is stale and matches no later node, even
/// when its slot is reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId {
    index: u32,
    generation: u32,
}

/// Measures the leaves of a tree, such as text.
pub trait Measure {
    /// The size of the leaf `node` without its padding, in dp. `max_width` and `max_height` are the
    /// space available to the content, `None` for unbounded. Negative, NaN and infinite results
    /// count as 0.
    ///
    /// Results are cached. Call [`LayoutTree::mark_dirty`] when the content of a leaf changes.
    fn measure(
        &mut self,
        node: NodeId,
        max_width: Option<f32>,
        max_height: Option<f32>,
    ) -> (f32, f32);
}

/// Cache key for a content-size query: the bits of the available and the definite width and height.
/// `None` is `u32::MAX`, a NaN that no size has.
pub(crate) type SizeKey = [u32; 4];

pub(crate) struct Node {
    pub style: LayoutStyle,
    pub measured_leaf: bool,
    pub children: Vec<NodeId>,
    pub parent: Option<NodeId>,
    pub dirty: bool,
    pub frame: LayoutFrame,
    /// Border-box size of the last layout, as bits. The frames below a clean node are valid for it.
    pub laid_out: Option<(u32, u32)>,
    /// Cached content sizes, oldest first, at most `flex::MAX_CACHED_SIZES`. Cleared when the node
    /// or a descendant is dirtied.
    pub sizes: Vec<(SizeKey, (f32, f32))>,
    /// The depth `sizes` and `laid_out` were computed at (see `flex::fit_caches`).
    pub cache_depth: usize,
    /// How many levels below this node the cached results depend on. One past the last level laid
    /// out when the depth cap cut the subtree.
    pub reach: usize,
    /// Cached answer of `flex::holds_ratio`. Cleared when the node or a descendant is dirtied.
    pub holds_ratio: Option<bool>,
    /// Scratch space of [`LayoutTree::set_children`].
    mark: u32,
}

struct Slot {
    generation: u32,
    node: Option<Node>,
}

/// A tree of styled nodes, and their frames from the last [`LayoutTree::compute`].
#[derive(Default)]
pub struct LayoutTree {
    slots: Vec<Slot>,
    free: Vec<u32>,
    /// The last stamp handed out by [`LayoutTree::stamps`].
    pub(crate) stamp: u32,
    /// Counts a tree that stays too deep once, not on every pass.
    pub(crate) depth_warned: bool,
    pub(crate) depth_cuts: u32,
    /// Child visits and ancestor steps of `set_children`, for the complexity test.
    #[cfg(test)]
    pub(crate) set_children_ops: usize,
    /// Items looked at while breaking rows into lines, for the complexity test.
    #[cfg(test)]
    pub(crate) line_steps: usize,
}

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

    /// How many times the tree became deeper than 256 levels since the last call. Nodes below that
    /// level get a zero size. A tree that stays too deep counts once. This crate does not log, so
    /// the caller should report it.
    pub fn take_depth_cuts(&mut self) -> u32 {
        std::mem::take(&mut self.depth_cuts)
    }

    /// Adds a node without a parent. A `measured_leaf` gets its size from the [`Measure`] passed to
    /// [`LayoutTree::compute`] instead of from its children. The style is cleaned as
    /// [`LayoutStyle`] describes.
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

    /// Number of live nodes. Scans every slot.
    pub fn node_count(&self) -> usize {
        self.slots.iter().filter(|s| s.node.is_some()).count()
    }

    /// Whether `n` is a live node.
    pub fn contains(&self, n: NodeId) -> bool {
        self.node(n).is_some()
    }

    /// Replaces the node's style, cleaned as in [`LayoutTree::new_node`], and marks it dirty. Does
    /// nothing for a stale id.
    pub fn set_style(&mut self, n: NodeId, s: LayoutStyle) {
        if let Some(node) = self.node_mut(n) {
            node.style = flex::sanitize_style(s);
            self.mark_dirty(n);
        }
    }

    /// Marks `n` and its ancestors dirty, for example because its text changed.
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
                break; // a cycle, which `set_children` refuses
            }
        }
    }

    /// Replaces the children of `n`. Stale ids, duplicates, `n` itself and ancestors of `n` are
    /// ignored. A child of another parent is moved. Dropped children stay alive without a parent.
    ///
    /// Linear in the number of children, the depth of `n`, and the child counts of the parents that
    /// lose a child.
    pub fn set_children(&mut self, n: NodeId, children: &[NodeId]) {
        if !self.contains(n) {
            return;
        }
        // The ancestor and kept marks cannot clash: an ancestor of `n` is never kept as its child.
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
                break; // a cycle, which `set_children` refuses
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
        // From here on `kept` marks may be overwritten.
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

    /// Returns the first of three consecutive stamps that no node holds. Resets every mark before
    /// the counter wraps.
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

    /// Removes `n` and its subtree. Their ids become stale.
    pub fn remove(&mut self, n: NodeId) {
        let Some(node) = self.node(n) else { return };
        if let Some(p) = node.parent {
            // Subtrees are usually removed last child first.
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

    /// Lays out the subtree under `root` within `available` (width, height) dp and measures leaves
    /// with `m`. Clean subtrees keep their frames. Does nothing for a stale root.
    pub fn compute(&mut self, root: NodeId, available: (f32, f32), m: &mut dyn Measure) {
        if self.contains(root) {
            flex::layout_root(self, root, available, m);
        }
    }

    /// The node's box relative to its parent's border box, from the last [`LayoutTree::compute`]
    /// that reached it. Zero for stale ids and for nodes never laid out. A detached node keeps its
    /// last frame.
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
