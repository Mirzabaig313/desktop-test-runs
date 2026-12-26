//! Merged semantics (see [`BuildCx::set_merge_semantics`](crate::BuildCx::set_merge_semantics)):
//! which painted elements a merged element takes in, and the name they give it.
//!
//! One rule, [`keeps_node`], decides both what has a node and what is read into a name, so a
//! descendant's text is read in exactly one place: its own node or its merged ancestor's name.

use framebind_text::hash::{FxBuildHasher, FxHashMap};

use super::{faded, runs_on_click};
use crate::element::{Element, ElementId, Tree};
use crate::paint::Hit;
use crate::semantics::{LiveRegion, Role, Semantics};

/// What one tree build knows of the merged elements. Made for one build and dropped with it,
/// so no name outlives the tree that carries it (the lock path wipes the tree's texts, and no
/// copy is kept here).
pub(super) struct Merges {
    /// Whether the paint holds a merged element. Without one nothing is merged away and
    /// nothing is allocated: a tree with no merge builds as it did before merges existed.
    any: bool,
    /// For each element looked at: the merged element whose merge takes in its children,
    /// if any.
    over: FxHashMap<ElementId, Option<ElementId>>,
    /// The elements met on the way up, given the answer found at the top.
    path: Vec<ElementId>,
    /// The elements a name walk has still to visit.
    stack: Vec<ElementId>,
    /// The one buffer every name of the build is written in.
    name: String,
}

impl Merges {
    /// The merges of the paint `hits`, as `tree` holds them. Paint reaches an element only
    /// through its painted parent, so a merged element above a painted one is painted too.
    pub fn of(tree: &Tree, hits: &[Hit]) -> Merges {
        let merged = |h: &Hit| tree.elements.get(h.id).is_some_and(|e| e.merge_semantics);
        let any = hits.iter().any(merged);
        let room = if any { hits.len() } else { 0 };
        Merges {
            any,
            over: FxHashMap::with_capacity_and_hasher(room, FxBuildHasher::default()),
            path: Vec::new(),
            stack: Vec::new(),
            name: String::new(),
        }
    }

    /// The merged ancestor that takes `id` in, if any: `id` does not keep a node of its own
    /// ([`keeps_node`]), and the nearest ancestor that is merged or keeps a node is merged. The
    /// caller merges `id` away only when that ancestor has a node in the build.
    pub fn merged_into(&mut self, tree: &Tree, id: ElementId) -> Option<ElementId> {
        if !self.any {
            return None;
        }
        self.merge_over(tree, id).filter(|&m| m != id)
    }

    /// The merged element whose merge takes in `id`'s children: `id` itself when it is merged,
    /// none when it keeps a node of its own, else its parent's. Each element looked at is
    /// remembered, so a build walks each ancestor chain once.
    fn merge_over(&mut self, tree: &Tree, id: ElementId) -> Option<ElementId> {
        self.path.clear();
        let mut at = Some(id);
        let answer = loop {
            let Some(e) = at else { break None };
            if let Some(&known) = self.over.get(&e) {
                break known;
            }
            let Some(element) = tree.elements.get(e) else {
                break None;
            };
            self.path.push(e);
            if element.merge_semantics {
                break Some(e);
            }
            // `Tree::set_children` refuses cycles; the bound is a second guard.
            if stands_alone(element) || self.path.len() > tree.elements.len() {
                break None;
            }
            at = element.parent;
        };
        for &e in &self.path {
            self.over.insert(e, answer);
        }
        answer
    }

    /// The name of the merged element `m`: what its merged descendants say, joined with ", ",
    /// depth first through the element tree with each element's on-top children after its
    /// others (the tree's reading order). A hidden or faded-out element, and one that keeps a
    /// node of its own, adds nothing, nor does anything it holds. `None` when nothing is read.
    pub fn name(&mut self, tree: &Tree, m: ElementId) -> Option<String> {
        self.name.clear();
        self.stack.clear();
        if let Some(element) = tree.elements.get(m) {
            push_children(&mut self.stack, tree, element);
        }
        let mut steps = 0;
        while let Some(e) = self.stack.pop() {
            // `Tree::set_children` refuses cycles; the bound is a second guard.
            steps += 1;
            if steps > tree.elements.len() {
                break;
            }
            let Some(element) = tree.elements.get(e) else {
                continue;
            };
            let hidden = element.semantics.as_ref().is_some_and(|s| s.hidden) || faded(element);
            if hidden || keeps_node(element) {
                continue;
            }
            read_into(&mut self.name, element);
            push_children(&mut self.stack, tree, element);
        }
        // An exact copy for the node: the buffer stays for the next name.
        (!self.name.is_empty()).then(|| self.name.as_str().to_owned())
    }
}

/// Pushes `element`'s children so they pop in reading order: the others, then the on-top ones.
fn push_children(stack: &mut Vec<ElementId>, tree: &Tree, element: &Element) {
    let on_top = |c: &ElementId| tree.elements.get(*c).is_some_and(|el| el.on_top);
    let children = &element.children;
    stack.extend(children.iter().filter(|c| on_top(c)).rev());
    stack.extend(children.iter().filter(|c| !on_top(c)).rev());
}

/// Whether `element` keeps a node of its own inside a merge, so nothing of it joins the merged
/// name: it is merged itself, or it [stands alone](stands_alone).
pub(super) fn keeps_node(element: &Element) -> bool {
    element.merge_semantics || stands_alone(element)
}

/// Whether `element` stands on its own inside a merge: a text that may be a secret (decided on
/// the element, before any of its semantics is read), something a click runs, a text input,
/// an adjustable or paging element, one with extra actions, a live or modal one, or a
/// [container of a set](holds_a_set). Whether it is disabled does not count, so the tree's
/// shape does not follow the enabled state.
fn stands_alone(element: &Element) -> bool {
    element.text.as_ref().is_some_and(|t| t.holds_secret())
        || runs_on_click(element)
        || element.text_input.is_some()
        || element.on_adjust.is_some()
        || element.on_scroll_page.is_some()
        || !element.a11y_actions.is_empty()
        || element
            .semantics
            .as_ref()
            .is_some_and(|s| s.live != LiveRegion::Off || s.modal || holds_a_set(s.role))
}

/// Whether `role` is a container of a set whose items keep nodes: a list, a radio group, a tab
/// list, a menu or a list box. Merged away, it would lose its set size, and its items their
/// group.
fn holds_a_set(role: Role) -> bool {
    matches!(
        role,
        Role::List | Role::RadioGroup | Role::TabList | Role::Menu | Role::ListBox
    )
}

/// Appends what `element` says to `name`: its label, then a label's value (a text's text, as
/// its default semantics give it; an editor's text comes from its text input, never from here).
fn read_into(name: &mut String, element: &Element) {
    match &element.semantics {
        Some(s) => {
            append(name, s.label.as_deref());
            if s.role == Role::Label {
                append(name, s.value.as_deref());
            }
        }
        None => {
            let text = element.text.as_ref().filter(|t| t.edit.is_none());
            append(name, text.map(|t| t.content.as_str()));
        }
    }
}

/// Appends `part` to `name`, after ", " when `name` holds something. An empty part adds nothing.
fn append(name: &mut String, part: Option<&str>) {
    let Some(part) = part.filter(|p| !p.is_empty()) else {
        return;
    };
    if !name.is_empty() {
        name.push_str(", ");
    }
    name.push_str(part);
}

/// The role of a merged element's node when it is a named element with no role of its own: a
/// group, which services read, where a generic container is passed through and its name lost.
/// `None` otherwise: the semantics' role holds.
pub(super) fn named_group(semantics: &Semantics) -> Option<accesskit::Role> {
    (semantics.role == Role::Group && semantics.label.is_some()).then_some(accesskit::Role::Group)
}
