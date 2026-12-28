//! Merged semantics ([`BuildCx::set_merge_semantics`](crate::BuildCx::set_merge_semantics)): which
//! elements a merged element takes in, and the name they give it.
//!
//! [`keeps_node`] decides both, so each text is read in one place: in a node of its own or in the
//! merged name.

use framebind_text::hash::{FxBuildHasher, FxHashMap};

use super::{left_out, runs_on_click};
use crate::element::{Element, ElementId, Tree};
use crate::paint::Hit;
use crate::semantics::{LiveRegion, Role, Semantics};

/// The merged elements of one tree build. It is dropped with the build, so no copy of a text
/// outlives it.
pub(super) struct Merges {
    /// Whether anything is merged. Without a merge nothing is allocated.
    any: bool,
    /// For each element looked at, the merged element that takes in its children.
    over: FxHashMap<ElementId, Option<ElementId>>,
    /// The elements passed on the way up.
    path: Vec<ElementId>,
    /// The elements a name still has to visit.
    stack: Vec<ElementId>,
    /// The buffer that every name is written in.
    name: String,
}

impl Merges {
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

    /// The merged ancestor that takes `id` in, if any. The caller has to check that this ancestor
    /// has a node.
    pub fn merged_into(&mut self, tree: &Tree, id: ElementId) -> Option<ElementId> {
        if !self.any {
            return None;
        }
        self.merge_over(tree, id).filter(|&m| m != id)
    }

    /// The merged element that takes in the children of `id`. The answer is remembered for every
    /// element on the way up.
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
            // The bound guards against a cycle, which `Tree::set_children` refuses.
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

    /// The name of the merged element `m`: the texts of its descendants in reading order, joined
    /// with ", ". Hidden and faded-out elements and those that keep a node are left out with their
    /// subtrees. `None` when there is no text.
    pub fn name(&mut self, tree: &Tree, m: ElementId) -> Option<String> {
        self.name.clear();
        self.stack.clear();
        if let Some(element) = tree.elements.get(m) {
            push_children(&mut self.stack, tree, element);
        }
        let mut steps = 0;
        while let Some(e) = self.stack.pop() {
            // The bound guards against a cycle, which `Tree::set_children` refuses.
            steps += 1;
            if steps > tree.elements.len() {
                break;
            }
            let Some(element) = tree.elements.get(e) else {
                continue;
            };
            if left_out(element) || keeps_node(element) {
                continue;
            }
            read_into(&mut self.name, element);
            push_children(&mut self.stack, tree, element);
        }
        (!self.name.is_empty()).then(|| self.name.as_str().to_owned())
    }
}

/// Pushes the children so that the on-top ones are popped last.
fn push_children(stack: &mut Vec<ElementId>, tree: &Tree, element: &Element) {
    let on_top = |c: &ElementId| tree.elements.get(*c).is_some_and(|el| el.on_top);
    let children = &element.children;
    stack.extend(children.iter().filter(|c| on_top(c)).rev());
    stack.extend(children.iter().filter(|c| !on_top(c)).rev());
}

/// Whether `element` keeps a node of its own inside a merge and adds nothing to the name.
pub(super) fn keeps_node(element: &Element) -> bool {
    element.merge_semantics || stands_alone(element)
}

/// Whether `element` needs a node of its own: a secret text, a control, or the container of a set.
/// Being disabled makes no difference, so that the shape of the tree stays the same.
fn stands_alone(element: &Element) -> bool {
    element.text.as_ref().is_some_and(|t| t.holds_secret())
        || runs_on_click(element)
        || element.rare.text_input.is_some()
        || element.rare.on_adjust.is_some()
        || element.rare.on_scroll_page.is_some()
        || !element.rare.a11y_actions.is_empty()
        || element
            .semantics
            .as_ref()
            .is_some_and(|s| s.live != LiveRegion::Off || s.modal || holds_a_set(s.role))
}

/// Merged away, these would lose their set size, and their items the group.
fn holds_a_set(role: Role) -> bool {
    matches!(
        role,
        Role::List | Role::RadioGroup | Role::TabList | Role::Menu | Role::ListBox
    )
}

/// Appends the label of `element`, and the value too if it is a label. An editor's text is never
/// read here.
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

/// Appends `part`, separated by ", ".
fn append(name: &mut String, part: Option<&str>) {
    let Some(part) = part.filter(|p| !p.is_empty()) else {
        return;
    };
    if !name.is_empty() {
        name.push_str(", ");
    }
    name.push_str(part);
}

/// The role of a merged element that has a name but no role. Services skip a generic container and
/// would lose the name.
pub(super) fn named_group(semantics: &Semantics) -> Option<accesskit::Role> {
    (semantics.role == Role::Group && semantics.label.is_some()).then_some(accesskit::Role::Group)
}
