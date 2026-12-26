//! The accessibility tree: an [`accesskit::TreeUpdate`] built from the element tree and the
//! boxes of the last paint, which a platform adapter hands to the screen reader.
//!
//! Coordinates: the window root carries the viewport scale as its transform, and every other
//! node's bounds are its painted box in absolute dp. Painted boxes already hold the
//! translations and clips of their ancestors, so no other node has a transform of its own.

use std::rc::Rc;

use accesskit::{
    Action, Affine, Node, NodeId, Orientation, Rect, TextPosition, TextSelection, Toggled, TreeId,
    TreeInfo, TreeUpdate,
};
use framebind_text::EditBuffer;
use framebind_text::hash::{FxBuildHasher, FxHashMap, FxHashSet};

use crate::announce::Urgency;
use crate::editable::{RunsKey, TextRuns};
use crate::element::{Element, ElementId, Tree, wipe};
use crate::gesture::Axis;
use crate::paint::{Hit, Lift, outside};
use crate::semantics::{A11yAction, LiveRegion, RangeValue, Role, Semantics};
use crate::style::opacity;
use crate::text_input::InputKind;
use merge::Merges;
pub(crate) use modal::{PaintOrder, modal_in_tree, modal_root, reachable_inputs, shown_in_tree};
use node_text::set_label_value_error;

mod merge;
mod modal;
mod node_text;

/// The window root, parent of the element tree. Every other node's id comes from [`A11yIds`].
pub(crate) const ROOT: NodeId = NodeId(0);

/// Reported to services as the toolkit that made the tree, until the app names its own (see
/// [`App::set_toolkit_name`](crate::App::set_toolkit_name)). Taken from the crate's name so it
/// follows a rename.
pub(crate) const DEFAULT_TOOLKIT: &str = env!("CARGO_PKG_NAME");

/// The class name of the button node an extra action
/// ([`BuildCx::accessibility_action`](crate::BuildCx::accessibility_action)) is in the tree. It
/// lies over its owner's whole box and nothing of it is drawn, so a platform adapter that has
/// custom actions offers it as one of those instead of a button, and leaves it out of a hit
/// test. No other node carries a class name.
pub const EXTRA_ACTION_CLASS: &str = "framebind.extra_action";

/// Which node of an element: the element itself, or one it brings along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    Element,
    /// Text run number `n` of a text input's text: a laid-out line, or a piece of a long one
    /// (see [`TextRuns`]).
    TextLine(u32),
    /// The element's extra action number `n`
    /// ([`BuildCx::accessibility_action`](crate::BuildCx::accessibility_action)).
    Action(u32),
}

/// Node ids for elements and their parts, from a counter starting at 1 (0 is [`ROOT`]).
///
/// A number is never handed out twice in one app, even after its element is removed: the
/// platform adapter maps ids to its own ids for good, so a reused number would make a stale
/// reference from the screen reader land on a different element.
#[derive(Default)]
pub(crate) struct A11yIds {
    /// The last number handed out.
    last: u64,
    ids: FxHashMap<(ElementId, Part), NodeId>,
    keys: FxHashMap<NodeId, (ElementId, Part)>,
    /// The nodes of the last build: all a service may act on.
    built: FxHashSet<NodeId>,
    /// Whether each text input was masked when last built.
    masked: FxHashMap<ElementId, bool>,
}

impl A11yIds {
    /// The id of `element`'s `part`, made on first request.
    pub fn id(&mut self, element: ElementId, part: Part) -> NodeId {
        let (last, keys) = (&mut self.last, &mut self.keys);
        *self.ids.entry((element, part)).or_insert_with(|| {
            *last += 1;
            let id = NodeId(*last);
            keys.insert(id, (element, part));
            id
        })
    }

    /// A number of its own for a node no element owns (an
    /// [announcement](crate::announce)'s): from the same counter, so never one handed out
    /// before or after.
    pub fn fresh(&mut self) -> NodeId {
        self.last += 1;
        NodeId(self.last)
    }

    /// What `id` was made for, while its element is alive (as of the last build).
    pub fn key(&self, id: NodeId) -> Option<(ElementId, Part)> {
        self.keys.get(&id).copied()
    }

    /// What `id` was made for, when it is a node of the last build. An element that is alive
    /// but was culled or hidden then keeps its id, yet is no target: the service was not
    /// given its node.
    pub fn built(&self, id: NodeId) -> Option<(ElementId, Part)> {
        self.built.contains(&id).then(|| self.key(id)).flatten()
    }

    /// `element`'s own id, if it has one (a lookup: nothing is made).
    #[cfg(test)]
    pub fn get(&self, element: ElementId) -> Option<NodeId> {
        self.ids.get(&(element, Part::Element)).copied()
    }

    /// Drops the entries of removed elements. Their numbers are not handed out again.
    fn drop_dead(&mut self, tree: &Tree) {
        self.ids.retain(|(e, _), _| tree.elements.contains(*e));
        self.keys.retain(|_, (e, _)| tree.elements.contains(*e));
        self.masked.retain(|e, _| tree.elements.contains(*e));
    }

    /// Notes whether the text input `e` is masked. When it turns masked, its node and its runs
    /// get new ids: a node kept across the change would be updated from the text to bullets,
    /// and an adapter reports such an update with the old text (Android's `TextChanged` puts
    /// it in `beforeText`). A node removed and one added carry no text.
    fn note_masked(&mut self, e: ElementId, masked: bool) {
        if self.masked.insert(e, masked) == Some(false) && masked {
            self.forget_text_nodes(e);
        }
    }

    /// Notes that `e` is built without a text input's text. When it held shown text the last
    /// time, its node and runs get new ids, for the same reason as in [`A11yIds::note_masked`]:
    /// a kept node would be updated from that text to none.
    fn note_no_text(&mut self, e: ElementId) {
        if self.masked.remove(&e) == Some(false) {
            self.forget_text_nodes(e);
        }
    }

    /// Drops the ids of `e`'s node and its runs, so they are made anew.
    fn forget_text_nodes(&mut self, e: ElementId) {
        let text = |(owner, part): &(ElementId, Part)| {
            *owner == e && matches!(part, Part::Element | Part::TextLine(_))
        };
        self.ids.retain(|key, _| !text(key));
        self.keys.retain(|_, key| !text(key));
    }
}

/// A full tree: the window root ([`ROOT`]; `viewport` is in physical px, and the root's
/// bounds are that size in dp), and below it every element in `hits` (the last paint) that is
/// still alive, neither hidden nor faded fully out (opacity 0) nor under such an element,
/// not clipped to nothing, and not behind a shown [modal](crate::Semantics::modal) element
/// (the modal node carries AccessKit's `modal` flag).
///
/// Each node's parent is its nearest such ancestor (the root when it has none), and siblings
/// keep paint order; an element's [extra actions](crate::BuildCx::accessibility_action) follow its
/// children as buttons over its box. `focus` is the focused element's node, or the root when
/// that element has none.
///
/// A text input's node takes its role from its config's kind, its value from its buffer
/// (one bullet per grapheme while masked), and its text runs as its first children, from
/// `fields`. Its label is also its placeholder (see
/// [`Semantics::label`](crate::Semantics::label)). The element that paints its text, when it
/// is another one, has no node: the runs stand for it.
///
/// A [merged](crate::BuildCx::set_merge_semantics) element is one node named by its
/// descendants; those that do not keep a node of their own have none, and what they hold
/// hangs under the merged node.
///
/// An [on-top](crate::BuildCx::set_on_top) element is painted without its ancestors' clips
/// (but its nearest clipping scroller's), and it still hangs under its nearest included
/// ancestor here. That ancestor must be a
/// non-clipping, non-`GenericContainer` node, or AccessKit may filter the on-top element out
/// when it lies outside a clipping ancestor (its filter skips generic containers to find the
/// parent whose clip it checks).
pub(crate) fn build(
    tree: &Tree,
    hits: &[Hit],
    ids: &mut A11yIds,
    viewport: (u32, u32),
    focus: Option<ElementId>,
    fields: &FxHashMap<ElementId, FieldText>,
    toolkit: &str,
) -> TreeUpdate {
    ids.drop_dead(tree);
    let window = window_node(tree, viewport);
    let mut nodes = vec![(ROOT, window)];
    // Every painted element met so far: the index of its node, or `None` when it is left out
    // (hidden, or under a hidden element).
    let mut met: FxHashMap<ElementId, Option<usize>> =
        FxHashMap::with_capacity_and_hasher(hits.len(), FxBuildHasher::default());
    // Extra-action nodes, as (owner's index, id): added to the owner's children last.
    let mut extras: Vec<(usize, NodeId)> = Vec::new();
    // Editors whose text input's runs stand for them, with the input's index: what hangs under
    // an editor hangs under its input.
    let mut editors: FxHashMap<ElementId, usize> = FxHashMap::default();
    let stops = scroll_stops(tree, hits, &|e| fields.contains_key(&e));
    let modal = modal_root(tree, hits);
    let mut merges = Merges::of(tree, hits);
    for hit in hits {
        // Removed since the paint (its subtree went with it).
        let Some(element) = tree.elements.get(hit.id) else {
            continue;
        };
        let at = (hit, element, modal);
        let Some((mut semantics, parent)) = placed(tree, at, &mut met, &editors, &mut merges)
        else {
            continue;
        };
        if element.merge_semantics && semantics.label.is_none() {
            semantics.label = merges.name(tree, hit.id);
        }
        let bounds = rect(hit);
        let field = element.text_input.as_ref().and(fields.get(&hit.id));
        match field {
            Some(f) => ids.note_masked(hit.id, f.masked),
            // No longer a text input to us (its buffer is gone): a node that held shown text
            // must not be kept either.
            None => ids.note_no_text(hit.id),
        }
        let id = ids.id(hit.id, Part::Element);
        let merged = element.merge_semantics;
        let mut node = Node::new(node_role(field, &semantics, merged));
        node.set_bounds(bounds);
        // Taken, not cloned: nothing below reads them.
        set_label_value_error(
            &mut node,
            semantics.label.take(),
            semantics.value.take(),
            semantics.error.take(),
            field,
        );
        set_flags(&mut node, &semantics, modal == Some(hit.id));
        add_actions(
            &mut node,
            element,
            &semantics,
            field,
            stops.contains(&hit.id),
        );
        nodes[parent].1.push_child(id);
        if tree.is_pinned(hit.id) {
            put_first(&mut nodes[parent].1);
        }
        let index = nodes.len();
        let runs =
            field.map(|f| text_runs(&mut node, ids, hit, f, &semantics, &mut editors, index));
        nodes.push((id, node));
        nodes.extend(runs.into_iter().flatten());
        met.insert(hit.id, Some(index));
        // A disabled element offers none of its extra actions either.
        let actions = if semantics.disabled {
            &[][..]
        } else {
            &element.a11y_actions[..]
        };
        let owner = (hit, bounds, index);
        push_extra_actions(ids, owner, actions, &mut nodes, &mut extras);
    }
    finish(ids, nodes, extras, &met, focus, toolkit)
}

/// Moves `node`'s last child to the front.
fn put_first(node: &mut Node) {
    let mut children = node.children().to_vec();
    children.rotate_right(1);
    node.set_children(children);
}

/// The window root's node: `viewport` (physical px) in dp, scaled by the tree's scale.
fn window_node(tree: &Tree, viewport: (u32, u32)) -> Node {
    let scale = f64::from(tree.scale);
    let mut window = Node::new(accesskit::Role::Window);
    window.set_transform(Affine::scale(scale));
    window.set_bounds(Rect {
        x0: 0.0,
        y0: 0.0,
        x1: f64::from(viewport.0) / scale,
        y1: f64::from(viewport.1) / scale,
    });
    window
}

/// Where `hit` (painted as `element`, with `modal` the shown modal element) goes in [`build`]:
/// its semantics and the index of the node it hangs under, or `None` when it gets no node of
/// its own (behind the modal, met already, an editor whose input stands for it, clipped away,
/// left out by being hidden or faded, or taken into a merged ancestor; `met` records the last
/// two).
fn placed(
    tree: &Tree,
    (hit, element, modal): (&Hit, &Element, Option<ElementId>),
    met: &mut FxHashMap<ElementId, Option<usize>>,
    editors: &FxHashMap<ElementId, usize>,
    merges: &mut Merges,
) -> Option<(Semantics, usize)> {
    // Behind a shown modal element: no node, as if clipped away. What lies inside the
    // modal hangs under its nearest included ancestor (the root, when all of them are
    // behind it).
    if modal.is_some_and(|m| !tree.within(hit.id, m)) {
        return None;
    }
    if met.contains_key(&hit.id) {
        return None;
    }
    if let Some(&input) = editors.get(&hit.id) {
        met.insert(hit.id, Some(input));
        return None;
    }
    // No node (its painted children, if any, hang under its nearest included ancestor).
    if clipped_away(tree, element, hit) {
        return None;
    }
    let semantics = tree.semantics_of(hit.id)?;
    let parent = match parent_index(tree, met, element.parent) {
        Some(parent) if !semantics.hidden && !faded(element) => parent,
        _ => {
            met.insert(hit.id, None);
            return None;
        }
    };
    // Its merged ancestor's node stands for it: what keeps a node inside it hangs there. An
    // ancestor with no node in this build (clipped to nothing) merges nothing.
    if let Some(m) = merges.merged_into(tree, hit.id)
        && matches!(met.get(&m), Some(Some(_)))
    {
        met.insert(hit.id, Some(parent));
        return None;
    }
    Some((semantics, parent))
}

/// The node's role: a text input's from its kind, a [named group](merge::named_group) for a
/// `merged` element with a name and no role of its own, else the semantics' role.
fn node_role(field: Option<&FieldText>, semantics: &Semantics, merged: bool) -> accesskit::Role {
    match field {
        Some(f) => f.role,
        None => merged
            .then(|| merge::named_group(semantics))
            .flatten()
            .unwrap_or_else(|| role(semantics.role)),
    }
}

/// The node's state flags from `semantics`, and AccessKit's `modal` flag when `modal`.
fn set_flags(node: &mut Node, semantics: &Semantics, modal: bool) {
    if semantics.disabled {
        node.set_disabled();
    }
    if let Some(on) = semantics.toggled {
        node.set_toggled(match (semantics.mixed, on) {
            (true, _) => Toggled::Mixed,
            (false, true) => Toggled::True,
            (false, false) => Toggled::False,
        });
    }
    if let Some(selected) = semantics.selected {
        node.set_selected(selected);
    }
    if let Some(expanded) = semantics.expanded {
        node.set_expanded(expanded);
    }
    if semantics.live == LiveRegion::Polite {
        node.set_live(accesskit::Live::Polite);
    }
    if let Some(size) = semantics.set_size {
        node.set_size_of_set(size);
    }
    if let Some(position) = semantics.position {
        node.set_position_in_set(position);
    }
    if let Some(range) = semantics.range {
        set_range(node, range);
    }
    if semantics.role == Role::ScrollView {
        node.set_clips_children();
    }
    // A tab list is a row: adapters lay its set out as one row (a list's is one column).
    if semantics.role == Role::TabList {
        node.set_orientation(Orientation::Horizontal);
    }
    if modal {
        node.set_modal();
    }
}

/// The node's numeric value, its ends and its step from `range`, as [`RangeValue::checked`]
/// gives them: a range that is not usable sets nothing, so a widget's bug costs the node its
/// numbers, never the tree.
fn set_range(node: &mut Node, range: RangeValue) {
    let Some(RangeValue {
        value,
        min,
        max,
        step,
    }) = range.checked()
    else {
        return;
    };
    node.set_numeric_value(f64::from(value));
    node.set_min_numeric_value(f64::from(min));
    node.set_max_numeric_value(f64::from(max));
    if let Some(step) = step {
        node.set_numeric_value_step(f64::from(step));
    }
}

/// The node's click, focus, adjust and page actions; a `stop` is a scroll stop of its own.
fn add_actions(
    node: &mut Node,
    element: &Element,
    semantics: &Semantics,
    field: Option<&FieldText>,
    stop: bool,
) {
    // Exactly what `App::accessibility_action` carries out; a disabled element offers
    // nothing. A scroll stop and an adjustable element take the focus, and nothing to click.
    if focusable(element, field.is_some()) {
        node.add_action(Action::Click);
        node.add_action(Action::Focus);
    } else if stop || adjustable(element) {
        node.add_action(Action::Focus);
    }
    if let Some(action) = expand_action(element) {
        node.add_action(action);
    }
    if adjust_range(element).is_some() {
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
        node.add_action(Action::SetValue);
    }
    if element.on_scroll_page.is_some() && !semantics.disabled {
        scroll_actions(node, element);
    }
}

/// A text input's run nodes, hung under `node` with its selection set on it; its editor, when
/// another element, is recorded in `editors` under the input's `index`.
fn text_runs(
    node: &mut Node,
    ids: &mut A11yIds,
    hit: &Hit,
    f: &FieldText,
    semantics: &Semantics,
    editors: &mut FxHashMap<ElementId, usize>,
    index: usize,
) -> Vec<(NodeId, Node)> {
    let runs = run_nodes(ids, hit, f);
    if !semantics.disabled {
        node.add_action(Action::SetTextSelection);
    }
    if f.read_only {
        node.set_read_only();
    }
    for (run, _) in &runs {
        node.push_child(*run);
    }
    let at = |(run, character_index): (u32, usize)| {
        let node = runs.get(usize::try_from(run).ok()?)?.0;
        Some(TextPosition {
            node,
            character_index,
        })
    };
    // Never empty: every text has at least one run.
    if let (Some(anchor), Some(focus)) = (at(f.anchor), at(f.focus)) {
        node.set_text_selection(TextSelection { anchor, focus });
    }
    if f.editor != hit.id {
        editors.insert(f.editor, index);
    }
    runs
}

/// A button node of the class [`EXTRA_ACTION_CLASS`] over the owner's box for each of `actions`;
/// `owner` is the owner's hit, its
/// bounds and its node's index. Each is recorded in `extras`, to join the owner's children last.
/// An action whose label is empty now is left out, so no service can ask for it.
fn push_extra_actions(
    ids: &mut A11yIds,
    owner: (&Hit, Rect, usize),
    actions: &[A11yAction],
    nodes: &mut Vec<(NodeId, Node)>,
    extras: &mut Vec<(usize, NodeId)>,
) {
    let (hit, bounds, index) = owner;
    for (n, action) in (0..).zip(actions) {
        if action.label.is_empty() {
            continue;
        }
        let id = ids.id(hit.id, Part::Action(n));
        let mut button = Node::new(accesskit::Role::Button);
        button.set_bounds(bounds);
        button.set_label(action.label.clone());
        button.set_class_name(EXTRA_ACTION_CLASS);
        button.add_action(Action::Click);
        nodes.push((id, button));
        extras.push((index, id));
    }
}

/// The update [`build`] returns: the extra actions joined to their owners, the focus mapped to
/// its node (the root without one), and the built ids recorded.
fn finish(
    ids: &mut A11yIds,
    mut nodes: Vec<(NodeId, Node)>,
    extras: Vec<(usize, NodeId)>,
    met: &FxHashMap<ElementId, Option<usize>>,
    focus: Option<ElementId>,
    toolkit: &str,
) -> TreeUpdate {
    for (owner, id) in extras {
        nodes[owner].1.push_child(id);
    }
    let focus = focus
        .and_then(|e| met.get(&e).copied().flatten())
        .map_or(ROOT, |index| nodes[index].0);
    ids.built = nodes.iter().map(|(id, _)| *id).collect();
    let mut info = TreeInfo::new(ROOT);
    info.toolkit_name = Some(toolkit.to_owned());
    TreeUpdate {
        nodes,
        tree: Some(info),
        tree_id: TreeId::ROOT,
        focus,
    }
}

/// Adds the shown [announcements](crate::announce) to `update`, a tree [`build`] just made, as
/// `(id, text, urgency)`: each a [live](accesskit::Live) label after the root's other children,
/// with the text as its value (a label's text, as Android's adapter reads it) and the urgency
/// as its politeness.
///
/// The adapter speaks a live node when it is added or its text or politeness changes, so each
/// announcement has an id never used before (the same text twice in a row is two new nodes,
/// both heard), and is built the same way in every build that keeps it (no second event). It
/// has no size, so neither touch exploration nor the app's hit testing finds it, and no action,
/// so a service has nothing to do with it. It is not in [`A11yIds::built`]: an action aimed at
/// it maps to no element and is refused.
pub(crate) fn add_announcements(
    update: &mut TreeUpdate,
    announcements: &mut dyn Iterator<Item = (NodeId, &str, Urgency)>,
) {
    let Some(root) = update.nodes.iter().position(|(n, _)| *n == ROOT) else {
        return;
    };
    for (id, text, urgency) in announcements {
        let mut node = Node::new(accesskit::Role::Label);
        node.set_bounds(Rect::ZERO);
        node.set_touch_transparent();
        // A copy of exactly its length, which the tree owns: ours is wiped when it goes.
        node.set_value(text);
        node.set_live(match urgency {
            Urgency::Polite => accesskit::Live::Polite,
            Urgency::Assertive => accesskit::Live::Assertive,
        });
        update.nodes[root].1.push_child(id);
        update.nodes.push((id, node));
    }
}

/// The index of the node a child of `parent` hangs under: its nearest met ancestor's (0, the
/// window root, when it has none). `None` when that ancestor, or an unpainted one on the way,
/// is left out.
fn parent_index(
    tree: &Tree,
    met: &FxHashMap<ElementId, Option<usize>>,
    mut parent: Option<ElementId>,
) -> Option<usize> {
    while let Some(id) = parent {
        if let Some(&index) = met.get(&id) {
            return index;
        }
        // Paint meets a parent before its children, so this walks only past ancestors that
        // were not painted (or are gone), and their hidden flag still holds for the subtree.
        let element = tree.elements.get(id)?;
        if element.semantics.as_ref().is_some_and(|s| s.hidden) || faded(element) {
            return None;
        }
        parent = element.parent;
    }
    Some(0)
}

/// A scroll position this close to an end (dp) is at it: layout float noise is no room.
const SCROLL_END_DP: f32 = 0.5;

/// A scroller's page actions and position. The way is its pan axis: sideways only for a
/// horizontal pan. AccessKit's action handler returns nothing, so a page that did not move
/// never reaches the platform: a way is offered only while there is room that way, by the
/// [position](crate::BuildCx::bind_scroll_position). Without one both ways are offered.
fn scroll_actions(node: &mut Node, element: &Element) {
    let horizontal = scroll_axis(element) == Axis::Horizontal;
    let position = scroll_position(element);
    let (back, forward) = if horizontal {
        (Action::ScrollLeft, Action::ScrollRight)
    } else {
        (Action::ScrollUp, Action::ScrollDown)
    };
    if let Some((offset, max)) = position {
        let (offset, max) = (f64::from(offset), f64::from(max));
        if horizontal {
            node.set_scroll_x(offset);
            node.set_scroll_x_min(0.0);
            node.set_scroll_x_max(max);
        } else {
            node.set_scroll_y(offset);
            node.set_scroll_y_min(0.0);
            node.set_scroll_y_max(max);
        }
    }
    let (room_back, room_forward) = page_room(element);
    if room_back {
        node.add_action(back);
    }
    if room_forward {
        node.add_action(forward);
    }
}

/// The axis a scroller pages along: sideways only for a horizontal pan.
pub(crate) fn scroll_axis(element: &Element) -> Axis {
    if element.on_pan.is_some() && element.pan_axis == Axis::Horizontal {
        Axis::Horizontal
    } else {
        Axis::Vertical
    }
}

/// A scroller's [position](crate::BuildCx::bind_scroll_position), `(offset, max)` with the offset
/// clamped into `0..=max`; `None` without a finite one.
pub(crate) fn scroll_position(element: &Element) -> Option<(f32, f32)> {
    element
        .scroll_position
        .filter(|(offset, max)| offset.is_finite() && max.is_finite())
        .map(|(offset, max)| {
            let max = max.max(0.0);
            (offset.clamp(0.0, max), max)
        })
}

/// Whether a scroller has room to page back and forward, by its position (both ways without
/// one).
fn page_room(element: &Element) -> (bool, bool) {
    let position = scroll_position(element);
    (
        position.is_none_or(|(offset, _)| offset > SCROLL_END_DP),
        position.is_none_or(|(offset, max)| offset < max - SCROLL_END_DP),
    )
}

/// Whether `element` is [disabled](crate::Semantics::disabled).
pub(crate) fn disabled(element: &Element) -> bool {
    element.semantics.as_ref().is_some_and(|s| s.disabled)
}

/// Whether a service may click and focus `element`: it is not disabled, and it is a text
/// input whose buffer is alive (`input_alive`), or it has something a click runs
/// (`on_activate` or a tap handler; a press handler alone only shows a pressed look).
pub(crate) fn focusable(element: &Element, input_alive: bool) -> bool {
    !disabled(element)
        && match element.text_input {
            Some(_) => input_alive,
            None => runs_on_click(element),
        }
}

/// Whether `element` has something a click runs: `on_activate` or a tap handler (a press
/// handler alone only shows a pressed look). Disabled or not.
pub(crate) fn runs_on_click(element: &Element) -> bool {
    element.on_activate.is_some() || element.on_tap.is_some() || element.on_tap_at.is_some()
}

/// What a service may ask of a [disclosure](crate::Semantics::expanded): Expand while it is
/// closed, Collapse while it is open, each carried out as a click. `None` for an element that
/// opens nothing, a text input, a disabled element, or one with nothing a click runs.
pub(crate) fn expand_action(element: &Element) -> Option<Action> {
    if disabled(element) || element.text_input.is_some() || !runs_on_click(element) {
        return None;
    }
    match element.semantics.as_ref()?.expanded? {
        true => Some(Action::Collapse),
        false => Some(Action::Expand),
    }
}

/// Whether `element` is adjustable ([`BuildCx::on_adjust`](crate::BuildCx::on_adjust)) and not
/// disabled: it takes the focus, though a click may run nothing on it.
pub(crate) fn adjustable(element: &Element) -> bool {
    element.on_adjust.is_some() && !disabled(element)
}

/// The usable range of an [`adjustable`] element, which a service's Increment, Decrement and
/// SetValue and the adjustable keys need: its [`Semantics::range`](crate::Semantics::range) as
/// [`RangeValue::checked`] gives it. `None` for an element that is not adjustable or has no
/// usable range.
pub(crate) fn adjust_range(element: &Element) -> Option<RangeValue> {
    if !adjustable(element) {
        return None;
    }
    element.semantics.as_ref()?.range?.checked()
}

/// Whether `element` takes keyboard and accessibility focus as a control: it is [`focusable`]
/// (`input_alive` for a text input) or [`adjustable`]. Scroll stops are the other focus stops.
pub(crate) fn takes_control_focus(element: &Element, input_alive: bool) -> bool {
    focusable(element, input_alive) || adjustable(element)
}

/// One stop of the keyboard's focus order.
#[derive(Clone, Copy)]
pub(crate) struct Stop {
    pub id: ElementId,
    /// The outermost focus group the element is inside (see
    /// [`BuildCx::set_focus_group`](crate::BuildCx::set_focus_group)).
    group: Option<ElementId>,
    /// Whether the element says it is the chosen one of its set: selected, or a toggled radio.
    chosen: bool,
}

/// Whether `s` is the chosen one of its set, where a focus group is entered: a selected member, or
/// a radio that is on (a radio's state is `toggled`, not `selected`).
fn is_chosen(s: &Semantics) -> bool {
    s.selected == Some(true) || (s.role == Role::Radio && s.toggled == Some(true))
}

/// The keyboard's focus order, and where an element is in it (see [`focus_order`]).
pub(crate) struct FocusOrder {
    pub order: Vec<Stop>,
    /// How many of `order` come before `from`, and whether `from` is in it; `None` for no
    /// `from`, or a removed one.
    before: Option<(usize, bool)>,
    /// The outermost focus group `from` is inside, whether or not it is in `order`.
    from_group: Option<ElementId>,
}

impl FocusOrder {
    /// The elements of the order.
    pub fn ids(&self) -> impl DoubleEndedIterator<Item = ElementId> + '_ {
        self.order.iter().map(|stop| stop.id)
    }

    /// The first stop to look at when moving from `from`, and whether the move wrapped around
    /// an end to reach it. `order` is not empty.
    fn first_candidate(&self, forward: bool) -> (usize, bool) {
        let n = self.order.len();
        match (self.before, forward) {
            (None, true) => (0, false),
            (None, false) => (n - 1, false),
            (Some((i, true)), true) => ((i + 1) % n, i + 1 == n),
            (Some((i, true)), false) => ((i + n - 1) % n, i == 0),
            (Some((k, false)), true) if k < n => (k, false),
            (Some((_, false)), true) => (0, true),
            (Some((k, false)), false) if k > 0 => (k - 1, false),
            (Some((_, false)), false) => (n - 1, true),
        }
    }

    /// The next element (the previous one when `!forward`) from `from`, and whether the move
    /// wrapped around an end; from no `from`, the first (last) one. A focus group is one stop:
    /// a move from inside one leaves it, and a move into one lands on its selected member,
    /// else its first (last, going backwards). `None` when the order is empty, or when the
    /// only stops are `from`'s own group.
    pub fn step(&self, forward: bool) -> Option<(ElementId, bool)> {
        let n = self.order.len();
        if n == 0 {
            return None;
        }
        let (mut at, mut wrapped) = self.first_candidate(forward);
        if let Some(own) = self.from_group {
            // Past the rest of the group `from` is in; the bound covers an order that is all
            // of it.
            let mut passed = 0;
            while self.order[at].group == Some(own) {
                passed += 1;
                if passed == n {
                    return None;
                }
                wrapped |= if forward { at + 1 == n } else { at == 0 };
                at = if forward {
                    (at + 1) % n
                } else {
                    (at + n - 1) % n
                };
            }
        }
        Some((self.order[self.entry(at, forward)].id, wrapped))
    }

    /// The next stop (the previous one when `!forward`) that `inside` says no to, from where this
    /// order counts; round an end when there is none before it. When every stop is inside, the
    /// first (the last) of them all. `None` when there is no stop.
    pub fn past(&self, forward: bool, inside: impl Fn(ElementId) -> bool) -> Option<ElementId> {
        let n = self.order.len();
        if n == 0 {
            return None;
        }
        let (first, _) = self.first_candidate(forward);
        let at = (0..n)
            .map(|i| (if forward { first + i } else { first + n - i }) % n)
            .find(|&at| !inside(self.order[at].id))
            .unwrap_or(if forward { 0 } else { n - 1 });
        Some(self.order[self.entry(at, forward)].id)
    }

    /// The elements that moves from outside every group land on, from the first on (from the
    /// last back when `!forward`): each stop in no group, and one member of each group, the one
    /// [`step`](Self::step) enters it at.
    pub fn entries(&self, forward: bool) -> impl Iterator<Item = ElementId> + '_ {
        let n = self.order.len();
        let mut next = if forward { Some(0) } else { n.checked_sub(1) };
        std::iter::from_fn(move || {
            let at = next.filter(|&at| at < n)?;
            let (first, last) = self.members(at);
            next = if forward {
                Some(last + 1)
            } else {
                first.checked_sub(1)
            };
            Some(self.order[self.entry(at, forward)].id)
        })
    }

    /// The stop a move that reaches `at` lands on: `at` itself, or for a stop inside a group the
    /// group's selected member, else its first (last) one.
    fn entry(&self, at: usize, forward: bool) -> usize {
        if self.order[at].group.is_none() {
            return at;
        }
        let (first, last) = self.members(at);
        (first..=last)
            .find(|&i| self.order[i].chosen)
            .unwrap_or(if forward { first } else { last })
    }

    /// The first and the last stop of the group that the stop `at` is in; `at` twice in none.
    fn members(&self, at: usize) -> (usize, usize) {
        let Some(group) = self.order[at].group else {
            return (at, at);
        };
        let mut first = at;
        while first > 0 && self.order[first - 1].group == Some(group) {
            first -= 1;
        }
        let mut last = at;
        while last + 1 < self.order.len() && self.order[last + 1].group == Some(group) {
            last += 1;
        }
        (first, last)
    }

    /// The neighbour of `from` inside its focus group (an arrow key), `None` at the group's end
    /// or when `from` is in no group.
    pub fn step_in_group(&self, forward: bool) -> Option<ElementId> {
        let group = self.from_group?;
        let at = match (self.before?, forward) {
            ((i, true), true) => i + 1,
            ((i, true), false) => i.checked_sub(1)?,
            ((k, false), true) => k,
            ((k, false), false) => k.checked_sub(1)?,
        };
        let stop = self.order.get(at).filter(|s| s.group == Some(group))?;
        Some(stop.id)
    }

    /// Whether `from` is inside a focus group.
    pub fn starts_in_group(&self) -> bool {
        self.from_group.is_some()
    }

    /// The outermost focus group `from` is inside.
    pub fn own_group(&self) -> Option<ElementId> {
        self.from_group
    }

    /// The focus group a move to the stop `id` enters from outside it, when none of its stops
    /// says it is the chosen one: the chosen member may be out of view, and so no stop (see
    /// [`out_of_view`]).
    pub fn enters_unchosen(&self, id: ElementId) -> Option<ElementId> {
        let stop = self.order.iter().find(|stop| stop.id == id)?;
        let group = stop.group.filter(|&g| Some(g) != self.from_group)?;
        let mut stops = self.order.iter().filter(|stop| stop.group == Some(group));
        (!stops.any(|stop| stop.chosen)).then_some(group)
    }
}

/// The member of a focus group, or of another part of the tree, that [`out_of_view`] looks for.
#[derive(Clone, Copy)]
pub(crate) enum Member {
    /// The one that says it is chosen.
    Chosen,
    /// The one after the member given.
    After(ElementId),
    /// The one before the member given.
    Before(ElementId),
    /// The first one.
    First,
}

/// The member `wanted` of the focus group `group`, of those that take the focus and that a scroller
/// can bring into view ([`can_be_revealed`]), whether or not they were painted, or that `seen` says
/// yes to; `None` when there is
/// none. For a move that no painted stop answers: the walk is of the group alone, once for such a
/// move.
pub(crate) fn out_of_view(
    tree: &Tree,
    input_alive: &dyn Fn(ElementId) -> bool,
    group: ElementId,
    wanted: Member,
    seen: &dyn Fn(ElementId) -> bool,
) -> Option<ElementId> {
    let mut stack = vec![group];
    let (mut last, mut passed) = (None, false);
    // `Tree::set_children` refuses cycles; the bound is a second guard.
    for _ in 0..=tree.elements.len() {
        let id = stack.pop()?;
        match wanted {
            Member::Before(from) if from == id => return last,
            Member::After(from) if from == id => passed = true,
            _ => {}
        }
        let Some(element) = tree.elements.get(id) else {
            continue;
        };
        let semantics = element.semantics.as_ref();
        if semantics.is_some_and(|s| s.hidden) || faded(element) {
            continue;
        }
        let alive = element.text_input.is_some() && input_alive(id);
        let asked = match wanted {
            Member::Chosen => semantics.is_some_and(is_chosen),
            Member::After(from) => passed && from != id,
            Member::Before(_) | Member::First => true,
        };
        if asked && takes_control_focus(element, alive) && (can_be_revealed(tree, id) || seen(id)) {
            match wanted {
                Member::Before(_) => last = Some(id),
                Member::Chosen | Member::After(_) | Member::First => return Some(id),
            }
        }
        stack.extend(element.children.iter().rev());
    }
    None
}

/// Whether a scroller can bring `e` into view: it has an [`on_reveal`](crate::BuildCx::on_reveal)
/// ancestor, no clip on the way to the nearest one cuts `e` off wholly, as a half-open box does
/// with what it has folded away, and nothing on the way covers the window, which is drawn at its corner
/// wherever a scroller has gone. By the last layout.
fn can_be_revealed(tree: &Tree, e: ElementId) -> bool {
    let Some(element) = tree.elements.get(e) else {
        return false;
    };
    let own = tree.layout.frame(element.node);
    let (mut lift, mut cur) = (Lift::SELF, element);
    for _ in 0..=tree.elements.len() {
        if cur.covers_window {
            return false;
        }
        let Some(parent) = cur.parent.and_then(|id| tree.elements.get(id)) else {
            return false;
        };
        let (at, size) = (tree.layout.frame(cur.node), tree.layout.frame(parent.node));
        lift = lift.up((at.x, at.y), (size.w, size.h), &parent.transform);
        if parent.on_reveal.is_some() {
            return true;
        }
        let seen = (lift.at.0, lift.at.1, lift.k * own.w, lift.k * own.h);
        if parent.visual.clip && outside(seen, (0.0, 0.0, size.w, size.h)) {
            return false;
        }
        cur = parent;
    }
    false
}

/// An element the walk of [`focus_order`] has still to visit.
struct Visit {
    id: ElementId,
    /// In a floating tool of `from`.
    tool: bool,
    /// Inside `from`.
    inside: bool,
    /// The outermost focus group above it.
    group: Option<ElementId>,
}

/// The keyboard's focus order, and where `from` is in it. `input_alive` tells whether a text
/// input's buffer is alive; `inputs_only` keeps text inputs alone (a soft keyboard's Tab).
///
/// The order is what the tree offers `Focus` on ([`takes_focus`] and [`shown`]), depth first
/// through the element tree with each element's on-top children after its others, which is
/// the tree's own order (it hangs an on-top element last under its parent, and a
/// [pinned](crate::BuildCx::set_pinned) one first), so the keyboard
/// and a screen reader agree. One exception: an on-top element inside `from`, and what it
/// holds, is a floating tool of the focused element (a text field's menu), which focus
/// passes over: it goes when its owner loses the focus.
///
/// A `from` that is not in the order (culled, say, or not focusable) counts from where it is
/// in that walk; a removed one, or `None`, starts from an end.
///
/// Each stop knows its outermost focus group. A group's stops are next to each other, since
/// the walk is depth first.
pub(crate) fn focus_order(
    tree: &Tree,
    hits: &[Hit],
    input_alive: &dyn Fn(ElementId) -> bool,
    from: Option<ElementId>,
    inputs_only: bool,
) -> FocusOrder {
    let last = last_hits(hits);
    let stops = if inputs_only {
        FxHashSet::default()
    } else {
        scroll_stops(tree, hits, input_alive)
    };
    let modal = modal_root(tree, hits);
    let mut order = Vec::new();
    let mut before = None;
    let mut from_group = None;
    let mut stack: Vec<Visit> = tree
        .root
        .iter()
        .map(|&id| Visit {
            id,
            tool: false,
            inside: false,
            group: None,
        })
        .collect();
    let mut steps = 0;
    while let Some(Visit {
        id,
        tool,
        inside,
        group,
    }) = stack.pop()
    {
        // `Tree::set_children` refuses cycles; the bound is a second guard.
        steps += 1;
        if steps > tree.elements.len() {
            break;
        }
        let Some(element) = tree.elements.get(id) else {
            continue;
        };
        let tool = tool || (inside && element.on_top);
        let alive = element.text_input.is_some() && input_alive(id);
        let reached = !tool
            && last.contains_key(&id)
            && (!inputs_only || alive)
            && takes_focus(element, alive, &stops, id)
            && shown_at(tree, last.get(&id).copied(), id, modal);
        if Some(id) == from {
            before = Some((order.len(), reached));
            from_group = group;
        }
        if reached {
            let chosen = element.semantics.as_ref().is_some_and(is_chosen);
            order.push(Stop { id, group, chosen });
        }
        let inside = inside || Some(id) == from;
        // The outermost group decides: an inner group's flag adds nothing.
        let group = group.or(element.focus_group.then_some(id));
        // Popped in order: the pinned ones, the others, then the on-top ones.
        let on_top = |c: &ElementId| tree.elements.get(*c).is_some_and(|el| el.on_top);
        let children = &element.children;
        let visit = |&id: &ElementId| Visit {
            id,
            tool,
            inside,
            group,
        };
        stack.extend(children.iter().filter(|c| on_top(c)).rev().map(visit));
        let pinned = |c: &ElementId| tree.is_pinned(*c);
        let rest = |c: &&ElementId| !on_top(c) && !pinned(c);
        stack.extend(children.iter().filter(rest).rev().map(visit));
        let first = |c: &&ElementId| !on_top(c) && pinned(c);
        stack.extend(children.iter().filter(first).rev().map(visit));
    }
    FocusOrder {
        order,
        before,
        from_group,
    }
}

/// Whether `element` (`id`) takes keyboard and accessibility focus: it is [`focusable`]
/// (`input_alive` for a text input) or [`adjustable`], or one of the scroll `stops`
/// ([`scroll_stops`]).
pub(crate) fn takes_focus(
    element: &Element,
    input_alive: bool,
    stops: &FxHashSet<ElementId>,
    id: ElementId,
) -> bool {
    takes_control_focus(element, input_alive) || stops.contains(&id)
}

/// The scrollers that are focus stops of their own: painted, shown, enabled
/// [`on_scroll_page`](crate::BuildCx::on_scroll_page) elements with room to page either way
/// and no painted, shown [focusable] or [adjustable] element inside. Without them a scroller of
/// text alone, or one whose controls are all past its edge, could never be scrolled by
/// keys; once a control inside shows, it is the stop instead.
pub(crate) fn scroll_stops(
    tree: &Tree,
    hits: &[Hit],
    input_alive: &dyn Fn(ElementId) -> bool,
) -> FxHashSet<ElementId> {
    let last = last_hits(hits);
    let modal = modal_root(tree, hits);
    let shown = |id: ElementId| shown_at(tree, last.get(&id).copied(), id, modal);
    let mut seen = FxHashSet::with_capacity_and_hasher(hits.len(), FxBuildHasher::default());
    let painted: Vec<ElementId> = hits
        .iter()
        .map(|h| h.id)
        .filter(|&id| seen.insert(id))
        .collect();
    // Every ancestor of a shown focusable element.
    let mut covered: FxHashSet<ElementId> = FxHashSet::default();
    for &id in &painted {
        let Some(el) = tree.elements.get(id) else {
            continue;
        };
        if !takes_control_focus(el, el.text_input.is_some() && input_alive(id)) || !shown(id) {
            continue;
        }
        let mut cur = el.parent;
        // `Tree::set_children` refuses cycles; the bound is a second guard.
        for _ in 0..=tree.elements.len() {
            let Some(p) = cur.filter(|p| covered.insert(*p)) else {
                break;
            };
            cur = tree.elements.get(p).and_then(|el| el.parent);
        }
    }
    painted
        .into_iter()
        .filter(|id| !covered.contains(id))
        .filter(|&id| {
            tree.elements.get(id).is_some_and(|el| {
                let (back, forward) = page_room(el);
                el.on_scroll_page.is_some() && !disabled(el) && (back || forward)
            }) && shown(id)
        })
        .collect()
}

/// Whether `element`'s painted box `hit` is clipped to nothing. Paint culls by what an
/// element draws, shadow included, so a box just past a clip's edge can be painted for its
/// shadow alone. A box that is zero-size in its layout (a wrapper) is not clipped away.
fn clipped_away(tree: &Tree, element: &Element, hit: &Hit) -> bool {
    let frame = tree.layout.frame(element.node);
    (hit.w <= 0.0 && frame.w > 0.0) || (hit.h <= 0.0 && frame.h > 0.0)
}

/// Whether `e` would have a node if the tree were built now: alive, in `hits` (the last
/// paint) and not clipped away there, neither it nor an ancestor hidden or faded out, and not
/// behind a shown [modal](crate::Semantics::modal) element. An action on an element that left
/// the screen since the last build is refused with it.
pub(crate) fn shown(tree: &Tree, hits: &[Hit], e: ElementId) -> bool {
    let modal = modal_root(tree, hits);
    shown_at(tree, hits.iter().rev().find(|h| h.id == e), e, modal)
}

/// The last hit of each painted element (the one [`shown`] finds), for callers that test many
/// elements: a lookup each instead of a scan of every hit.
fn last_hits(hits: &[Hit]) -> FxHashMap<ElementId, &Hit> {
    let mut last = FxHashMap::with_capacity_and_hasher(hits.len(), FxBuildHasher::default());
    for hit in hits {
        last.insert(hit.id, hit);
    }
    last
}

/// [`shown`], given `e`'s last hit (`None` when it was not painted) and the
/// [`modal_root`] (`None`: nothing is behind a modal element).
fn shown_at(tree: &Tree, hit: Option<&Hit>, e: ElementId, modal: Option<ElementId>) -> bool {
    let Some(element) = tree.elements.get(e) else {
        return false;
    };
    let Some(hit) = hit else {
        return false;
    };
    if clipped_away(tree, element, hit) {
        return false;
    }
    let mut inside = modal.is_none();
    let mut cur = Some(e);
    let mut steps = 0;
    while let Some(id) = cur {
        let Some(el) = tree.elements.get(id) else {
            return false;
        };
        if el.semantics.as_ref().is_some_and(|s| s.hidden) || faded(el) {
            return false;
        }
        inside |= Some(id) == modal;
        cur = el.parent;
        // `Tree::set_children` refuses cycles; the bound is a second guard.
        steps += 1;
        if steps > tree.elements.len() {
            return false;
        }
    }
    inside
}

/// [`shown`], or else made since the last paint (`Tree::unpainted`) under a shown painted
/// ancestor with nothing hidden or faded out between: what the next paint will show unless
/// it is culled. A key may act on such an element at once (a sheet built by the key before).
pub(crate) fn shown_or_new(tree: &Tree, hits: &[Hit], e: ElementId) -> bool {
    let mut cur = e;
    // `Tree::set_children` refuses cycles; the bound is a second guard.
    for _ in 0..=tree.elements.len() {
        if hits.iter().any(|h| h.id == cur) {
            return shown(tree, hits, cur);
        }
        let Some(el) = tree.elements.get(cur) else {
            return false;
        };
        let hidden = el.semantics.as_ref().is_some_and(|s| s.hidden) || faded(el);
        if hidden || !tree.unpainted.contains(&cur) {
            return false;
        }
        let Some(parent) = el.parent else {
            return false;
        };
        cur = parent;
    }
    false
}

/// A text input's runs as the last build gave them to the service, with the revision of the
/// text they cut. They hold byte ranges and lengths, never text.
pub(crate) struct BuiltText {
    revision: u64,
    runs: Rc<TextRuns>,
}

/// A text input's value and runs from an earlier build, kept by the app for the next one:
/// cutting runs reads the whole text, so an unchanged text is not read again. Never a
/// secret's text (a revealed password is read each time and wiped after).
///
/// The value it kept (a note's text, say) is wiped whenever it goes: replaced by a later
/// build's, forgotten with an input that left the paint, or cleared on the lock path.
pub(crate) struct CachedText {
    key: RunsKey,
    value: String,
    runs: Rc<TextRuns>,
}

impl Drop for CachedText {
    fn drop(&mut self) {
        wipe(&mut self.value);
    }
}

/// The bytes of `selection`'s ends in the text of the text input `e`, by the runs of the last
/// build (`built`): both ends must be runs of `e`'s node in that build. An index past its run's
/// end is the run's end. `None` when an end names anything else, or when `revision` (the
/// buffer's now) is not the one the runs were cut from: they name text that is gone.
pub(crate) fn selection_bytes(
    ids: &A11yIds,
    built: &FxHashMap<ElementId, BuiltText>,
    e: ElementId,
    revision: u64,
    selection: TextSelection,
) -> Option<(usize, usize)> {
    let text = built.get(&e).filter(|t| t.revision == revision)?;
    let byte = |p: TextPosition| match ids.built(p.node)? {
        (owner, Part::TextLine(run)) if owner == e => {
            text.runs.a11y_text_byte(run, p.character_index)
        }
        _ => None,
    };
    Some((byte(selection.anchor)?, byte(selection.focus)?))
}

/// Whether `element` is faded fully out: painted (and hit) but invisible, so it and its
/// subtree are left out as if hidden. Opacities multiply down the tree, so an element's
/// effective opacity is 0 exactly when its own or an ancestor's is; [`build`] checks each
/// ancestor as it hangs the subtree.
fn faded(element: &Element) -> bool {
    opacity(element.visual.opacity) <= 0.0
}

/// A text input's text runs: one `TextRun` node per run of `f`, placed in the editor's painted
/// box (the input's own box when the editor was not painted or its paint is not of this text).
fn run_nodes(ids: &mut A11yIds, hit: &Hit, f: &FieldText) -> Vec<(NodeId, Node)> {
    let mut out: Vec<(NodeId, Node)> = Vec::with_capacity(f.runs.runs.len());
    for (n, run) in (0..).zip(&f.runs.runs) {
        let id = ids.id(hit.id, Part::TextLine(n));
        let mut node = Node::new(accesskit::Role::TextRun);
        node.set_bounds(match (run.rect, &f.editor_hit) {
            (Some([x, y, w, h]), Some(editor)) => {
                // The run's box is in the editor's own dp, drawn `zoom` times as large.
                let z = editor.zoom;
                let (x, y) = (editor.origin.0 + z * x, editor.origin.1 + z * y);
                within(rect_of(x, y, z * w, z * h), rect(editor))
            }
            _ => rect(hit),
        });
        if f.masked {
            node.set_value(BULLET.repeat(run.lengths.len()));
        } else {
            node.set_value(&f.value[run.bytes.clone()]);
        }
        node.set_character_lengths(run.lengths.clone());
        if !run.word_starts.is_empty() {
            node.set_word_starts(run.word_starts.clone());
        }
        if run.continues
            && let Some((before, before_node)) = out.last_mut()
        {
            before_node.set_next_on_line(id);
            node.set_previous_on_line(*before);
        }
        out.push((id, node));
    }
    out
}

/// `r` pulled inside `clip`: the part of it that shows, or an empty box on `clip`'s nearest
/// edge when none does. A line scrolled out of its field keeps its run, so a service reads
/// the whole text, but it has no area on screen.
fn within(r: Rect, clip: Rect) -> Rect {
    let x = |v: f64| v.max(clip.x0).min(clip.x1);
    let y = |v: f64| v.max(clip.y0).min(clip.y1);
    Rect {
        x0: x(r.x0),
        y0: y(r.y0),
        x1: x(r.x1),
        y1: y(r.y1),
    }
}

fn rect_of(x: f32, y: f32, w: f32, h: f32) -> Rect {
    let (x, y) = (f64::from(x), f64::from(y));
    Rect {
        x0: x,
        y0: y,
        x1: x + f64::from(w),
        y1: y + f64::from(h),
    }
}

/// A painted box as a node's bounds (absolute dp).
fn rect(hit: &Hit) -> Rect {
    let (x, y) = (f64::from(hit.x), f64::from(hit.y));
    Rect {
        x0: x,
        y0: y,
        x1: x + f64::from(hit.w),
        y1: y + f64::from(hit.h),
    }
}

/// What a masked secret shows for each grapheme.
const BULLET: &str = "\u{2022}";

/// What a text input shows accessibility services: read from its buffer and its config by the
/// app (which calls the config with no tree borrow held), and from its editor's last paint.
pub(crate) struct FieldText {
    role: accesskit::Role,
    /// The text, or one bullet per grapheme while masked.
    value: String,
    masked: bool,
    runs: Rc<TextRuns>,
    /// The selection's ends as run and character index.
    anchor: (u32, usize),
    focus: (u32, usize),
    /// The element that paints the text: the input itself, or one inside it.
    editor: ElementId,
    /// The editor's box from the last paint, which the runs are placed in.
    editor_hit: Option<Hit>,
    /// `value` is a secret's text, so it is wiped when it goes.
    secret: bool,
    /// The buffer's revision the runs were cut from.
    revision: u64,
    /// The input takes no edit ([`InputConfig::read_only`](crate::InputConfig::read_only)).
    read_only: bool,
}

impl FieldText {
    /// `b`'s text as a text input whose config's kind is `kind` shows it, with the runs of
    /// `editor`, painted at `editor_hit`.
    ///
    /// Masked (a `PasswordInput` of bullets) while the kind is an unrevealed secret, and for a
    /// secret buffer unless the kind says it is revealed: masking never waits for a config to
    /// ask for it. A revealed secret is a `TextInput` with its text, as Android reads out a
    /// shown password.
    ///
    /// `cached` is what the last build kept for this input: its value and runs are reused
    /// when their [key](Tree::a11y_runs_key) is unchanged, and it is replaced by what this
    /// call made. It never keeps a secret's text.
    pub(crate) fn of(
        tree: &Tree,
        kind: InputKind,
        editor: ElementId,
        editor_hit: Option<Hit>,
        b: &EditBuffer,
        cached: &mut Option<CachedText>,
    ) -> FieldText {
        let revealed = kind == InputKind::Secret { revealed: true };
        let holds_secret = kind.holds_secret(b.is_secret());
        let masked = !revealed && holds_secret;
        let role = if masked {
            accesskit::Role::PasswordInput
        } else {
            match kind {
                InputKind::Text | InputKind::Secret { .. } => accesskit::Role::TextInput,
                InputKind::Multiline => accesskit::Role::MultilineTextInput,
                InputKind::Email => accesskit::Role::EmailInput,
                InputKind::Url => accesskit::Role::UrlInput,
                InputKind::Number => accesskit::Role::NumberInput,
            }
        };
        // A revealed secret kind over a plain buffer is a secret's text too.
        let secret = !masked && holds_secret;
        let key = tree.a11y_runs_key(editor, b, masked);
        let (value, runs) = match cached.as_ref().filter(|c| !secret && c.key == key) {
            Some(c) => (c.value.clone(), Rc::clone(&c.runs)),
            None => {
                let runs = Rc::new(tree.a11y_text_runs(editor, b, masked));
                let value = if masked {
                    // Masked, a character is a grapheme.
                    BULLET.repeat(runs.runs.iter().map(|r| r.lengths.len()).sum())
                } else {
                    b.text().to_owned()
                };
                *cached = (!secret).then(|| CachedText {
                    key,
                    value: value.clone(),
                    runs: Rc::clone(&runs),
                });
                (value, runs)
            }
        };
        FieldText {
            role,
            value,
            masked,
            anchor: runs.a11y_text_position(b.anchor()),
            focus: runs.a11y_text_position(b.focus()),
            runs,
            editor,
            editor_hit,
            secret,
            revision: b.revision(),
            read_only: false,
        }
    }

    /// With the node saying whether the input is read-only.
    pub(crate) fn with_read_only(mut self, read_only: bool) -> FieldText {
        self.read_only = read_only;
        self
    }

    /// Its runs and their revision, kept once the tree that holds them is built.
    pub(crate) fn into_built(self) -> BuiltText {
        BuiltText {
            revision: self.revision,
            runs: Rc::clone(&self.runs),
        }
    }
}

impl Drop for FieldText {
    fn drop(&mut self) {
        if self.secret {
            wipe(&mut self.value);
        }
    }
}

fn role(role: Role) -> accesskit::Role {
    match role {
        // Flattened by services: its children are read in its place (a named merged element
        // is a `Group` instead, see `node_role`).
        Role::Group => accesskit::Role::GenericContainer,
        Role::Label => accesskit::Role::Label,
        Role::Heading => accesskit::Role::Heading,
        Role::Button => accesskit::Role::Button,
        Role::Switch => accesskit::Role::Switch,
        Role::Image => accesskit::Role::Image,
        Role::ScrollView => accesskit::Role::ScrollView,
        Role::List => accesskit::Role::List,
        Role::ListItem => accesskit::Role::ListItem,
        Role::Dialog => accesskit::Role::Dialog,
        Role::ProgressIndicator => accesskit::Role::ProgressIndicator,
        Role::Checkbox => accesskit::Role::CheckBox,
        Role::RadioGroup => accesskit::Role::RadioGroup,
        Role::Radio => accesskit::Role::RadioButton,
        Role::Slider => accesskit::Role::Slider,
        Role::TabList => accesskit::Role::TabList,
        Role::Tab => accesskit::Role::Tab,
        Role::Menu => accesskit::Role::Menu,
        Role::MenuItem => accesskit::Role::MenuItem,
        Role::ListBox => accesskit::Role::ListBox,
        Role::ListBoxOption => accesskit::Role::ListBoxOption,
    }
}

#[cfg(test)]
mod tests;
