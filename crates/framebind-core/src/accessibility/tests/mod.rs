use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{
    Action, ActionData, ActionRequest, Affine, Node, NodeId, Rect, Role as AkRole, ScrollUnit,
    TextPosition, TextSelection, Toggled, TreeId, TreeUpdate,
};
use accesskit_consumer::{NodeRef, TreeChangeHandler};
use framebind_layout::{Dimension, Direction, LayoutStyle};
use framebind_render::color::Rgba;
use framebind_text::{EditBuffer, Font, TextPainter, TextStyle};

use super::{A11yIds, EXTRA_ACTION_CLASS, Part, ROOT};
use crate::{
    App, Axis, BuildCx, Capitalize, EditColors, Editable, ElementId, EnterAction, InputConfig,
    InputKind, PlatformRequest, Role, Semantics, ShadowStyle, Signal, TextInputConfig, Transform,
    Visual, signal,
};

const FONT: &[u8] = include_bytes!("../../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");
const INK: Rgba = Rgba(255, 255, 255, 255);
const SECOND_NS: i64 = 1_000_000_000;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

fn style() -> (TextStyle, Rgba) {
    (TextStyle::new(16.0).with_line_height(1.25), INK)
}

fn sized(w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

/// The app's tree, checked the way a platform adapter takes it: building a consumer tree
/// from it panics when it is malformed.
fn tree_of(app: &mut App) -> TreeUpdate {
    let update = app.accessibility_tree();
    drop(accesskit_consumer::Tree::new(update.clone(), false));
    update
}

/// Ignores every change: [`Consumer`] only checks that the updates apply.
struct Quiet;

impl TreeChangeHandler for Quiet {
    fn node_added(&mut self, _: &NodeRef) {}
    fn node_updated(&mut self, _: &NodeRef, _: &NodeRef) {}
    fn focus_moved(&mut self, _: Option<&NodeRef>, _: Option<&NodeRef>) {}
    fn node_removed(&mut self, _: &NodeRef) {}
}

/// A consumer tree kept across updates, as the adapter keeps one: each later full update
/// is applied to it, which panics when it does not fit.
#[derive(Default)]
struct Consumer(Option<accesskit_consumer::Tree>);

impl Consumer {
    fn take(&mut self, app: &mut App) -> TreeUpdate {
        self.take_with(app, &mut Quiet)
    }

    /// [`Consumer::take`], telling `handler` what changed.
    fn take_with(&mut self, app: &mut App, handler: &mut impl TreeChangeHandler) -> TreeUpdate {
        let update = tree_of(app);
        match &mut self.0 {
            None => self.0 = Some(accesskit_consumer::Tree::new(update.clone(), false)),
            Some(tree) => tree.update_and_process_changes(update.clone(), handler),
        }
        update
    }
}

/// Records the text a platform adapter reads from every updated node, as Android's does
/// to send `TextChanged` (old and new value, and the text of a node with text ranges).
#[derive(Default)]
struct Updated(Vec<String>);

impl TreeChangeHandler for Updated {
    fn node_added(&mut self, _: &NodeRef) {}
    fn node_updated(&mut self, old: &NodeRef, new: &NodeRef) {
        for n in [old, new] {
            self.0.extend(n.value());
            if n.supports_text_ranges() {
                self.0.push(n.document_range().text());
            }
        }
    }
    fn focus_moved(&mut self, _: Option<&NodeRef>, _: Option<&NodeRef>) {}
    fn node_removed(&mut self, _: &NodeRef) {}
}

fn node(update: &TreeUpdate, id: NodeId) -> &Node {
    &update
        .nodes
        .iter()
        .find(|(n, _)| *n == id)
        .unwrap_or_else(|| panic!("{id:?} is in the update"))
        .1
}

/// `e`'s node in `update`; panics when it has none.
fn node_of<'u>(app: &App, update: &'u TreeUpdate, e: ElementId) -> (NodeId, &'u Node) {
    let id = app.a11y_node(e).expect("the element has a node id");
    (id, node(update, id))
}

/// Whether `e` has a node in `update`.
fn has_node(app: &App, update: &TreeUpdate, e: ElementId) -> bool {
    app.a11y_node(e)
        .is_some_and(|id| update.nodes.iter().any(|(n, _)| *n == id))
}

/// `e`'s painted box as a node's bounds (absolute dp).
fn painted(app: &App, e: ElementId) -> Rect {
    let (x, y, w, h) = app.hit_box(e).expect("the element was painted");
    Rect {
        x0: f64::from(x),
        y0: f64::from(y),
        x1: f64::from(x) + f64::from(w),
        y1: f64::from(y) + f64::from(h),
    }
}

fn values(update: &TreeUpdate) -> Vec<&str> {
    update.nodes.iter().filter_map(|(_, n)| n.value()).collect()
}

#[test]
fn tree_has_root_and_labels() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let a = cx.text(|| "a".into(), style);
            let b = cx.text(|| "b".into(), style);
            let tap = cx.element();
            cx.bind_layout(tap, || sized(40.0, 20.0));
            cx.on_tap(tap, || {});
            cx.set_children(root, &[a, b, tap]);
            o.set(Some([root, a, b, tap]));
            root
        }
    });
    let [root, a, b, tap] = out.get().expect("built");
    app.set_viewport(400, 600, 2.0);
    let unpainted = tree_of(&mut app);
    assert_eq!(
        unpainted.nodes.len(),
        1,
        "before the first paint: the window alone"
    );
    assert_eq!(unpainted.focus, ROOT);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);

    let info = update.tree.as_ref().expect("a full tree carries its info");
    assert_eq!(info.root, ROOT);
    assert_eq!(info.toolkit_name.as_deref(), Some("framebind-core"));
    assert_eq!(update.tree_id, TreeId::ROOT);
    app.set_toolkit_name("my-app-ui");
    let renamed = tree_of(&mut app);
    let info = renamed.tree.as_ref().expect("a full tree carries its info");
    assert_eq!(info.toolkit_name.as_deref(), Some("my-app-ui"));
    assert_eq!(update.focus, ROOT, "nothing focused: the root");
    assert_eq!(update.nodes.len(), 5, "the window and four elements");

    let window = node(&update, ROOT);
    assert_eq!(window.role(), AkRole::Window);
    assert_eq!(window.transform(), Some(&Affine::scale(2.0)));
    assert_eq!(
        window.bounds(),
        Some(Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 200.0,
            y1: 300.0
        }),
        "the viewport in dp"
    );
    let (root_id, root_node) = node_of(&app, &update, root);
    assert_eq!(window.children(), [root_id]);
    assert_eq!(root_node.role(), AkRole::GenericContainer);
    assert_eq!(root_node.bounds(), Some(painted(&app, root)));

    let (a_id, a_node) = node_of(&app, &update, a);
    let (b_id, b_node) = node_of(&app, &update, b);
    let (tap_id, tap_node) = node_of(&app, &update, tap);
    assert_eq!(root_node.children(), [a_id, b_id, tap_id], "paint order");
    for (n, text, e) in [(a_node, "a", a), (b_node, "b", b)] {
        assert_eq!(n.role(), AkRole::Label);
        assert_eq!(n.value(), Some(text));
        assert_eq!(n.bounds(), Some(painted(&app, e)));
        assert!(n.transform().is_none(), "only the root has a transform");
        assert!(!n.supports_action(Action::Click));
        assert!(!n.supports_action(Action::Focus));
    }
    assert_eq!(tap_node.role(), AkRole::Button);
    // What a click reaches, a service may also focus.
    assert!(tap_node.supports_action(Action::Click));
    assert!(tap_node.supports_action(Action::Focus));
    let tap_box = painted(&app, tap);
    assert_eq!(tap_node.bounds(), Some(tap_box));
    assert_eq!(
        (tap_box.x1 - tap_box.x0, tap_box.y1 - tap_box.y0),
        (40.0, 20.0),
        "bounds are dp, not px"
    );
}

#[test]
fn semantics_become_node_properties() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let switch = cx.element();
            cx.bind_layout(switch, || sized(40.0, 20.0));
            cx.bind_semantics(switch, || Semantics {
                role: Role::Switch,
                label: Some("Wi-Fi".into()),
                toggled: Some(true),
                disabled: true,
                ..Semantics::default()
            });
            let list = cx.element();
            cx.bind_semantics(list, || Semantics {
                role: Role::List,
                set_size: Some(10_000),
                ..Semantics::default()
            });
            let item = cx.text(|| "row 7".into(), style);
            cx.bind_semantics(item, || Semantics {
                role: Role::ListItem,
                label: Some("Row 7".into()),
                selected: Some(false),
                position: Some(7),
                ..Semantics::default()
            });
            cx.set_children(list, &[item]);
            let status = cx.text(|| "Saved".into(), style);
            cx.bind_semantics(status, || Semantics {
                role: Role::Heading,
                value: Some("Saved".into()),
                live: crate::LiveRegion::Polite,
                ..Semantics::default()
            });
            let activated = cx.element();
            cx.bind_layout(activated, || sized(10.0, 10.0));
            cx.on_activate(activated, || {});
            let pressed = cx.element();
            cx.bind_layout(pressed, || sized(10.0, 10.0));
            cx.on_press_change(pressed, |_| {});
            cx.set_children(root, &[switch, list, status, activated, pressed]);
            o.set(Some([switch, list, item, status, activated, pressed]));
            root
        }
    });
    let [switch, list, item, status, activated, pressed] = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);

    let (_, n) = node_of(&app, &update, switch);
    assert_eq!(n.role(), AkRole::Switch);
    assert_eq!(n.label(), Some("Wi-Fi"));
    assert_eq!(n.placeholder(), None, "not a text input");
    assert_eq!(n.toggled(), Some(Toggled::True));
    assert!(n.is_disabled());
    assert!(n.live().is_none(), "not live: no property");

    let (item_id, list_node) = {
        let (_, l) = node_of(&app, &update, list);
        (node_of(&app, &update, item).0, l)
    };
    assert_eq!(list_node.role(), AkRole::List);
    assert_eq!(list_node.size_of_set(), Some(10_000));
    assert_eq!(list_node.children(), [item_id]);
    let (_, n) = node_of(&app, &update, item);
    assert_eq!(n.role(), AkRole::ListItem);
    assert_eq!(n.label(), Some("Row 7"));
    assert_eq!(n.is_selected(), Some(false));
    assert_eq!(n.position_in_set(), Some(7));
    assert!(!n.is_disabled());
    assert!(n.toggled().is_none());

    let (_, n) = node_of(&app, &update, status);
    assert_eq!(n.role(), AkRole::Heading);
    assert_eq!(n.value(), Some("Saved"));
    assert_eq!(n.live(), Some(accesskit::Live::Polite));

    // `on_activate` is what a click runs, so it makes the node clickable; a press handler
    // alone (a pressed look) gives a button with nothing for a click to run.
    let (_, n) = node_of(&app, &update, activated);
    assert!(n.supports_action(Action::Click) && n.supports_action(Action::Focus));
    let (_, n) = node_of(&app, &update, pressed);
    assert_eq!(n.role(), AkRole::Button);
    assert!(!n.supports_action(Action::Click));
    assert!(!n.supports_action(Action::Focus));
}

#[test]
fn hidden_and_culled_are_absent() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let group = cx.element();
            cx.bind_layout(group, || sized(100.0, 40.0));
            cx.bind_semantics(group, || Semantics {
                hidden: true,
                ..Semantics::default()
            });
            let inside = cx.text(|| "inside".into(), style);
            cx.set_children(group, &[inside]);

            let scroller = cx.element();
            cx.bind_layout(scroller, || sized(100.0, 50.0));
            cx.bind_visual(scroller, || Visual::default().clip(true));
            cx.bind_semantics(scroller, || Semantics {
                role: Role::ScrollView,
                ..Semantics::default()
            });
            cx.bind_transform(scroller, || Transform::translate(0.0, -50.0));
            let content = cx.element();
            // Its full height, as a scroll view's content keeps.
            cx.bind_layout(content, || LayoutStyle {
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            let top = cx.text(|| "top".into(), style);
            cx.bind_layout(top, || sized(100.0, 50.0));
            let bottom = cx.text(|| "bottom".into(), style);
            cx.bind_layout(bottom, || sized(100.0, 50.0));
            // Just below the clip, with a shadow that reaches into it: painted (to cull by
            // what it draws), but its box is clipped to nothing.
            let below = cx.text(|| "below".into(), style);
            cx.bind_layout(below, || sized(100.0, 50.0));
            cx.bind_visual(below, || {
                Visual::default().shadow(ShadowStyle {
                    dy: 2.0,
                    blur: 8.0,
                    color: INK,
                })
            });
            cx.set_children(content, &[top, bottom, below]);
            cx.set_children(scroller, &[content]);
            cx.set_children(root, &[group, scroller]);
            o.set(Some([group, inside, scroller, content, top, bottom, below]));
            root
        }
    });
    let [group, inside, scroller, content, top, bottom, below] = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    // Hidden is not culled: both were painted.
    assert!(app.hit_box(group).is_some() && app.hit_box(inside).is_some());
    // Scrolled wholly out of the clip: not painted.
    assert!(app.hit_box(top).is_none());
    // Painted for its shadow, with nothing of its own box showing.
    assert_eq!(app.hit_box(below).map(|(.., h)| h), Some(0.0));
    let update = tree_of(&mut app);

    assert!(!has_node(&app, &update, group));
    assert!(
        !has_node(&app, &update, inside),
        "a hidden subtree goes whole"
    );
    assert!(!has_node(&app, &update, top));
    assert!(!has_node(&app, &update, below), "only its shadow shows");
    assert!(!values(&update).contains(&"below"));
    assert!(!values(&update).contains(&"inside"));
    assert!(!values(&update).contains(&"top"));

    let (content_id, scroll_node) = {
        let (_, s) = node_of(&app, &update, scroller);
        (node_of(&app, &update, content).0, s)
    };
    assert_eq!(scroll_node.role(), AkRole::ScrollView);
    assert!(scroll_node.clips_children());
    assert_eq!(scroll_node.children(), [content_id]);
    let (bottom_id, bottom_node) = node_of(&app, &update, bottom);
    assert_eq!(node_of(&app, &update, content).1.children(), [bottom_id]);
    assert_eq!(bottom_node.bounds(), Some(painted(&app, bottom)));

    // Shown again: back in the tree.
    app.with_cx(|cx| {
        cx.bind_semantics(group, Semantics::default);
    });
    let update = tree_of(&mut app);
    assert!(has_node(&app, &update, group) && has_node(&app, &update, inside));
}

#[test]
fn ids_are_stable_and_never_reused() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let keep = cx.text(|| "keep".into(), style);
            let list = cx.element();
            let round = signal(0_u32);
            cx.bind_children(list, move |cx| {
                let n = round.get();
                vec![cx.text(move || format!("row {n}"), style)]
            });
            cx.set_children(root, &[keep, list]);
            o.set(Some((keep, list, round)));
            root
        }
    });
    let (keep, list, round) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let mut consumer = Consumer::default();
    let first = consumer.take(&mut app);
    let mut ids: Vec<u64> = first.nodes.iter().map(|(n, _)| n.0).collect();
    ids.sort_unstable();
    assert_eq!(ids, [0, 1, 2, 3, 4], "the root, then a counter from 1");

    let keep_id = app.a11y_node(keep).expect("keep has an id");
    let list_id = app.a11y_node(list).expect("the list has an id");
    let row_of = |app: &App| {
        let row = app.children_of(list)[0];
        (row, app.a11y_node(row))
    };
    let (mut row, row_id) = row_of(&app);
    let mut row_id = row_id.expect("the row has an id");

    // Another frame and another build: the same ids.
    app.repaint_all();
    assert!(app.frame(SECOND_NS).is_some());
    let again = consumer.take(&mut app);
    assert_eq!(app.a11y_node(keep), Some(keep_id));
    assert_eq!(app.a11y_node(row), Some(row_id));
    assert_eq!(first.nodes.len(), again.nodes.len());

    let mut seen = ids;
    for n in 1..=3 {
        app.update(|| round.set(n));
        let (new_row, _) = row_of(&app);
        assert_ne!(new_row, row, "the row is a new element");

        // Built before the frame: the old row is gone and the new one is not painted
        // yet, so neither has a node, and the tree is still well formed.
        let before = consumer.take(&mut app);
        assert!(!before.nodes.iter().any(|(id, _)| *id == row_id));
        assert_eq!(
            app.a11y_key(row_id),
            None,
            "a dead element's entry is dropped"
        );
        assert!(!has_node(&app, &before, new_row));

        assert!(app.frame(i64::from(n) * 2 * SECOND_NS).is_some());
        let update = consumer.take(&mut app);
        let new_id = app.a11y_node(new_row).expect("the new row has an id");
        assert!(!seen.contains(&new_id.0), "{new_id:?} was used before");
        assert!(new_id.0 > *seen.iter().max().expect("not empty"));
        assert_eq!(app.a11y_node(keep), Some(keep_id));
        assert_eq!(app.a11y_node(list), Some(list_id));
        assert_eq!(node(&update, list_id).children(), [new_id]);
        assert_eq!(app.a11y_key(new_id), Some((new_row, Part::Element)));
        seen.push(new_id.0);
        (row, row_id) = (new_row, new_id);
    }
}

#[test]
fn ids_map_both_ways() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let _app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let other = cx.element();
            cx.set_children(root, &[other]);
            o.set(Some([root, other]));
            root
        }
    });
    let [root, other] = out.get().expect("built");
    let mut ids = A11yIds::default();
    let parts = [
        (root, Part::Element),
        (root, Part::TextLine(0)),
        (root, Part::TextLine(1)),
        (root, Part::Action(0)),
        (other, Part::Element),
    ];
    for (n, (e, part)) in (1..).zip(parts) {
        assert_eq!(ids.id(e, part), NodeId(n), "numbers count from 1");
    }
    for (n, (e, part)) in (1..).zip(parts) {
        assert_eq!(ids.id(e, part), NodeId(n), "asked again: the same number");
        assert_eq!(ids.key(NodeId(n)), Some((e, part)));
    }
    assert_eq!(ids.key(ROOT), None, "the root is no element's");
    assert_eq!(ids.key(NodeId(99)), None);
}

#[test]
fn extra_actions_are_buttons_after_the_children() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let row = cx.element();
            cx.bind_layout(row, || sized(200.0, 48.0));
            let text = cx.text(|| "Note".into(), style);
            cx.set_children(row, &[text]);
            cx.accessibility_action(row, || "Delete".into(), || {});
            cx.accessibility_action(row, || "Archive".into(), || {});
            cx.set_children(root, &[row]);
            o.set(Some([row, text]));
            root
        }
    });
    let [row, text] = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);

    let (row_id, row_node) = node_of(&app, &update, row);
    let text_id = node_of(&app, &update, text).0;
    let children = row_node.children().to_vec();
    assert_eq!(children.len(), 3);
    assert_eq!(children[0], text_id, "the element's own children first");
    for (id, label, index) in [(children[1], "Delete", 0), (children[2], "Archive", 1)] {
        let n = node(&update, id);
        assert_eq!(n.role(), AkRole::Button);
        assert_eq!(n.label(), Some(label));
        assert!(n.supports_action(Action::Click));
        assert_eq!(n.class_name(), Some(EXTRA_ACTION_CLASS), "its mark");
        assert_eq!(n.bounds(), row_node.bounds(), "the element's box");
        assert_eq!(app.a11y_key(id), Some((row, Part::Action(index))));
    }
    assert!(!row_node.supports_action(Action::Click));
    let marked = update
        .nodes
        .iter()
        .filter(|(_, n)| n.class_name().is_some());
    assert_eq!(marked.count(), 2, "no other node carries a class name");

    // Built again: the same ids.
    let update = tree_of(&mut app);
    assert_eq!(node(&update, row_id).children(), children);
}

/// An action whose label is empty is not in the tree, so a request for it, or for one a service
/// read before, runs nothing; the others keep their ids.
#[test]
fn unnamed_extra_actions_are_left_out() {
    let ran = Rc::new(Cell::new(0));
    let (out, r) = (Rc::new(Cell::new(None)), ran.clone());
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let row = cx.element();
            cx.bind_layout(row, || sized(200.0, 48.0));
            let named = signal(true);
            let name = move || if named.get() { "Refresh" } else { "" }.to_owned();
            cx.accessibility_action(row, name, move || r.set(r.get() + 1));
            cx.accessibility_action(row, || "Archive".into(), || {});
            cx.set_children(root, &[row]);
            o.set(Some((row, named)));
            root
        }
    });
    let (row, named) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);
    let both = node_of(&app, &update, row).1.children().to_vec();
    assert_eq!(both.len(), 2);

    app.update(|| named.set(false));
    let update = tree_of(&mut app);
    assert_eq!(node_of(&app, &update, row).1.children(), &both[1..]);
    assert!(update.nodes.iter().all(|(id, _)| *id != both[0]));
    let asked = app.accessibility_action(accesskit::ActionRequest {
        action: Action::Click,
        target_tree: accesskit::TreeId::ROOT,
        target_node: both[0],
        data: None,
    });
    assert_eq!((asked, ran.get()), (false, 0));

    app.update(|| named.set(true));
    let update = tree_of(&mut app);
    assert_eq!(node_of(&app, &update, row).1.children(), both, "back");
}

#[test]
fn focus_maps_to_the_focused_node() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let button = cx.element();
            cx.bind_layout(button, || sized(40.0, 20.0));
            cx.on_tap(button, || {});
            let hidden = cx.element();
            cx.bind_layout(hidden, || sized(40.0, 20.0));
            cx.on_tap(hidden, || {});
            cx.bind_semantics(hidden, || Semantics {
                role: Role::Button,
                hidden: true,
                ..Semantics::default()
            });
            // Never attached under the root: never painted.
            let detached = cx.element();
            cx.set_children(root, &[button, hidden]);
            o.set(Some((cx.env(), [button, hidden, detached])));
            root
        }
    });
    let (env, [button, hidden, detached]) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.take_accessibility_change());
    assert_eq!(tree_of(&mut app).focus, ROOT);

    // A focus change alone wants no frame, but the tree is out of date.
    app.update(|| env.focus.set(Some(button)));
    assert_eq!(app.input_target(), None, "a button is no keyboard target");
    assert!(app.frame(SECOND_NS).is_none());
    assert!(app.take_accessibility_change());
    assert!(!app.take_accessibility_change());
    let update = tree_of(&mut app);
    assert_eq!(update.focus, node_of(&app, &update, button).0);

    // Focused but not in the tree: the root.
    for e in [hidden, detached] {
        app.update(|| env.focus.set(Some(e)));
        assert!(app.take_accessibility_change());
        assert_eq!(tree_of(&mut app).focus, ROOT);
    }
    app.update(|| env.focus.set(None));
    assert!(app.take_accessibility_change());
    assert_eq!(tree_of(&mut app).focus, ROOT);
}

#[test]
fn text_input_has_focus_action_and_no_text() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let field = cx.text(String::new, style);
            cx.bind_layout(field, || sized(200.0, 40.0));
            let buffer = signal(EditBuffer::new("hunter2"));
            // The editor shows the text itself: only the config masks it.
            let editable = cx.editable(field, buffer, || false, || false, colors);
            let focus = cx.env().focus;
            cx.on_tap(field, move || focus.set(Some(field)));
            cx.text_input(
                field,
                TextInputConfig::new(editable, buffer, || {
                    config(InputKind::Secret { revealed: false })
                }),
            );
            cx.set_children(root, &[field]);
            o.set(Some((field, focus)));
            root
        }
    });
    let (field, focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert_eq!(app.text_content(field).as_deref(), Some("hunter2"));
    app.update(|| focus.set(Some(field)));
    assert_eq!(app.input_target(), Some(field));
    app.frame(SECOND_NS);
    let update = tree_of(&mut app);

    let (id, n) = node_of(&app, &update, field);
    assert_eq!(update.focus, id);
    for action in [Action::Focus, Action::Click, Action::SetTextSelection] {
        assert!(n.supports_action(action), "{action:?}");
    }
    assert_eq!(n.value(), Some("•••••••"));
    assert!(!format!("{update:?}").contains("hunter2"));
}

fn colors() -> EditColors {
    EditColors {
        caret: INK,
        selection: INK,
        composing: INK,
    }
}

fn config(kind: InputKind) -> InputConfig {
    InputConfig {
        kind,
        action: EnterAction::Done,
        suggestions: false,
        capitalize: Capitalize::None,
        read_only: false,
        copy_allowed: true,
        autofill: None,
    }
}

fn wide(w: f32) -> LayoutStyle {
    LayoutStyle {
        width: Dimension::Dp(w),
        ..LayoutStyle::default()
    }
}

fn secret(text: &str) -> EditBuffer {
    let mut b = EditBuffer::new_secret();
    b.insert(text);
    b
}

/// A text input that is its own editor, painted once in a 400 × 600 dp window.
struct Field {
    app: App,
    e: ElementId,
    buffer: Signal<EditBuffer>,
    kind: Signal<InputKind>,
}

/// `layout` sizes the field. Its editor shows bullets while `mask` is set and `kind` is a
/// masked secret, as the field widget does; without `mask` only the config masks it.
fn field(text: EditBuffer, kind: InputKind, mask: bool, layout: LayoutStyle) -> Field {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let e = cx.text(String::new, style);
            cx.bind_layout(e, move || layout);
            let buffer = signal(text);
            let kind = signal(kind);
            let masked = move || mask && kind.get() == InputKind::Secret { revealed: false };
            let editable = cx.editable(e, buffer, masked, || false, colors);
            cx.text_input(
                e,
                TextInputConfig::new(editable, buffer, move || config(kind.get())),
            );
            cx.set_children(root, &[e]);
            o.set(Some((e, buffer, kind)));
            root
        }
    });
    let (e, buffer, kind) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    Field {
        app,
        e,
        buffer,
        kind,
    }
}

/// The text runs under `n`, in order.
fn runs_of<'u>(update: &'u TreeUpdate, n: &Node) -> Vec<(NodeId, &'u Node)> {
    n.children()
        .iter()
        .map(|&id| (id, node(update, id)))
        .filter(|(_, n)| n.role() == AkRole::TextRun)
        .collect()
}

fn run_values<'u>(runs: &[(NodeId, &'u Node)]) -> Vec<&'u str> {
    runs.iter()
        .map(|(_, n)| n.value().expect("a run has a value"))
        .collect()
}

fn find<'a>(n: NodeRef<'a>, id: NodeId) -> Option<NodeRef<'a>> {
    if n.locate().0 == id {
        return Some(n);
    }
    n.children().find_map(|c| find(c, id))
}

/// What a consumer makes of the text input `id`: its value, its whole text and its
/// selected text. Its text ranges must work.
fn read_back(update: &TreeUpdate, id: NodeId) -> (Option<String>, String, Option<String>) {
    let tree = accesskit_consumer::Tree::new(update.clone(), false);
    let n = find(tree.state().root(), id).expect("in the consumer's tree");
    assert!(n.supports_text_ranges());
    (
        n.value(),
        n.document_range().text(),
        n.text_selection().map(|r| r.text()),
    )
}

fn at(node: NodeId, character_index: usize) -> TextPosition {
    TextPosition {
        node,
        character_index,
    }
}

/// Every label, value and description in `update`.
fn strings(update: &TreeUpdate) -> Vec<&str> {
    update
        .nodes
        .iter()
        .flat_map(|(_, n)| [n.label(), n.value(), n.description()])
        .flatten()
        .collect()
}

#[test]
fn field_node_has_role_value_runs_and_selection() {
    let mut f = field(
        EditBuffer::new("hello world"),
        InputKind::Multiline,
        false,
        wide(60.0),
    );
    f.app.update(|| f.buffer.update(|b| b.select(6, 11)));
    assert!(f.app.frame(SECOND_NS).is_some());
    assert!(f.app.take_accessibility_change());
    let update = tree_of(&mut f.app);

    let (id, n) = node_of(&f.app, &update, f.e);
    assert_eq!(n.role(), AkRole::MultilineTextInput);
    assert_eq!(n.value(), Some("hello world"));
    for action in [Action::Focus, Action::Click, Action::SetTextSelection] {
        assert!(n.supports_action(action), "{action:?}");
    }
    let runs = runs_of(&update, n);
    assert_eq!(run_values(&runs), ["hello ", "world"]);
    assert_eq!(n.children().len(), 2, "the runs are its only children");
    for (i, (run_id, run)) in runs.iter().enumerate() {
        assert_eq!(run.character_lengths(), vec![1; run.value().unwrap().len()]);
        assert_eq!(run.word_starts(), [0]);
        assert_eq!(
            f.app.a11y_key(*run_id),
            Some((f.e, Part::TextLine(i as u32)))
        );
        assert!(run.transform().is_none());
        assert!(run.next_on_line().is_none() && run.previous_on_line().is_none());
    }
    // Each run is its line's box: 20 dp lines, one under the other, inside the field.
    let field_box = painted(&f.app, f.e);
    let (r0, r1) = (runs[0].1.bounds().unwrap(), runs[1].1.bounds().unwrap());
    assert_eq!(
        (r0.x0, r0.y0, r0.y1),
        (field_box.x0, field_box.y0, field_box.y0 + 20.0)
    );
    assert_eq!(
        (r1.x0, r1.y0, r1.y1),
        (field_box.x0, r0.y1, field_box.y0 + 40.0)
    );
    assert!(r0.x1 > r0.x0 && r0.x1 <= field_box.x1);
    assert_eq!(field_box.y1, r1.y1, "the field is its two lines tall");

    // "world" is the whole second run.
    assert_eq!(
        n.text_selection().copied(),
        Some(TextSelection {
            anchor: at(runs[1].0, 0),
            focus: at(runs[1].0, 5),
        })
    );
    let (value, text, selected) = read_back(&update, id);
    assert_eq!(value.as_deref(), Some("hello world"));
    assert_eq!(text, "hello world");
    assert_eq!(selected.as_deref(), Some("world"));

    // A backward selection keeps its ends: the anchor stays where it started.
    f.app.update(|| f.buffer.update(|b| b.select(8, 2)));
    assert!(f.app.frame(2 * SECOND_NS).is_some());
    let update = tree_of(&mut f.app);
    let n = node_of(&f.app, &update, f.e).1;
    assert_eq!(
        n.text_selection().copied(),
        Some(TextSelection {
            anchor: at(runs[1].0, 2),
            focus: at(runs[0].0, 2),
        })
    );
    assert_eq!(read_back(&update, id).2.as_deref(), Some("llo wo"));
}

#[test]
fn masked_secret_never_holds_text() {
    let masked = InputKind::Secret { revealed: false };
    for (buffer, kind, mask, graphemes) in [
        (secret("hunter2"), masked, true, 7),
        // A secret buffer is masked whatever its config says.
        (secret("hunter2"), InputKind::Text, true, 7),
        // All alike, or already bullets: AccessKit would pass these through unmasked.
        (secret("aaaa"), masked, true, 4),
        (secret("••••"), masked, true, 4),
        // A plain buffer in a masked config, its editor showing the text.
        (EditBuffer::new("aaaa"), masked, false, 4),
        (EditBuffer::new("hunter2"), masked, false, 7),
        (secret("a\u{1F44D}\u{1F3FD}a"), masked, true, 3),
    ] {
        let what = format!("{graphemes} graphemes, {kind:?}, mask {mask}");
        let mut f = field(buffer, kind, mask, wide(200.0));
        // The second grapheme.
        f.app.update(|| {
            f.buffer.update(|b| {
                let g: Vec<usize> = b.grapheme_indices().map(|(i, _)| i).collect();
                b.select(g[1], g[2]);
            });
        });
        assert!(f.app.frame(SECOND_NS).is_some());
        let update = tree_of(&mut f.app);
        let bullets = "•".repeat(graphemes);

        let (id, n) = node_of(&f.app, &update, f.e);
        assert_eq!(n.role(), AkRole::PasswordInput, "{what}");
        assert_eq!(n.value(), Some(bullets.as_str()), "{what}");
        let runs = runs_of(&update, n);
        assert_eq!(run_values(&runs).concat(), bullets, "{what}");
        for (_, run) in &runs {
            let value = run.value().unwrap();
            assert!(value.chars().all(|c| c == '•'), "{what}");
            assert_eq!(run.character_lengths(), vec![3; value.chars().count()]);
            assert!(run.word_starts().is_empty(), "{what}: words would show");
        }
        assert_eq!(
            n.text_selection().copied(),
            Some(TextSelection {
                anchor: at(runs[0].0, 1),
                focus: at(runs[0].0, 2),
            }),
            "{what}"
        );
        let debug = format!("{update:?}");
        assert!(!debug.contains("hunter"), "{what}");
        assert!(!debug.contains('\u{1F44D}'), "{what}");
        for s in strings(&update) {
            assert!(!s.contains('a') && !s.contains("hunter"), "{what}: {s:?}");
        }
        let (value, text, selected) = read_back(&update, id);
        assert_eq!(value, Some(bullets.clone()), "{what}");
        assert_eq!(text, bullets, "{what}");
        assert_eq!(selected.as_deref(), Some("•"), "{what}");
    }
}

#[test]
fn revealed_secret_is_readable_then_masked_again() {
    let mut f = field(
        secret("hunter2"),
        InputKind::Secret { revealed: true },
        true,
        wide(200.0),
    );
    let mut consumer = Consumer::default();
    let update = consumer.take(&mut f.app);
    let (id, n) = node_of(&f.app, &update, f.e);
    assert_eq!(n.role(), AkRole::TextInput);
    assert_eq!(n.value(), Some("hunter2"));
    let runs = runs_of(&update, n);
    assert_eq!(run_values(&runs), ["hunter2"]);
    assert_eq!(runs[0].1.word_starts(), [0]);
    assert_eq!(read_back(&update, id).0.as_deref(), Some("hunter2"));

    let run_ids: Vec<NodeId> = runs.iter().map(|(r, _)| *r).collect();

    // Masked again: the next tree has bullets only, its runs too.
    f.app
        .update(|| f.kind.set(InputKind::Secret { revealed: false }));
    // Built before the frame that repaints it, as an adapter may ask at any time: bullets
    // already, on new nodes.
    let mut updated = Updated::default();
    let early = consumer.take_with(&mut f.app, &mut updated);
    let (early_id, n) = node_of(&f.app, &early, f.e);
    assert_ne!(early_id, id);
    assert_eq!(n.value(), Some("•••••••"));
    assert_eq!(run_values(&runs_of(&early, n)), ["•••••••"]);
    assert!(!format!("{early:?}").contains("hunter"));
    assert!(f.app.frame(SECOND_NS).is_some());
    assert!(f.app.take_accessibility_change());
    let update = consumer.take_with(&mut f.app, &mut updated);
    let (new_id, n) = node_of(&f.app, &update, f.e);
    assert_eq!(new_id, early_id, "the paint keeps the new nodes");
    assert_eq!(n.role(), AkRole::PasswordInput);
    assert_eq!(n.value(), Some("•••••••"));
    let runs = runs_of(&update, n);
    assert_eq!(run_values(&runs), ["•••••••"]);
    assert!(!format!("{update:?}").contains("hunter2"));
    assert_eq!(read_back(&update, new_id).0.as_deref(), Some("•••••••"));
    // A node that changed from the text to bullets would be reported with both, the text
    // as the old value: the field and its runs are new nodes instead, and the old ones go.
    assert_ne!(new_id, id);
    assert!(runs.iter().all(|(r, _)| !run_ids.contains(r)));
    assert!(
        updated.0.iter().all(|s| !s.contains("hunter")),
        "{:?}",
        updated.0
    );
    for old in std::iter::once(id).chain(run_ids) {
        assert!(!update.nodes.iter().any(|(n, _)| *n == old));
        assert!(!click(&mut f.app, old), "the old node is gone");
        assert_eq!(f.app.a11y_key(old), None);
    }
    // Masked still: no new ids at each build.
    let again = consumer.take(&mut f.app);
    assert_eq!(node_of(&f.app, &again, f.e).0, new_id);

    // A reveal that repaints nothing (the editor never masks this plain buffer) still
    // changes the tree: its role and value.
    let mut g = field(
        EditBuffer::new("hunter2"),
        InputKind::Secret { revealed: false },
        false,
        wide(200.0),
    );
    assert!(g.app.take_accessibility_change());
    let mut consumer = Consumer::default();
    let update = consumer.take(&mut g.app);
    let (masked_id, n) = node_of(&g.app, &update, g.e);
    assert_eq!(n.value(), Some("•••••••"));
    g.app
        .update(|| g.kind.set(InputKind::Secret { revealed: true }));
    assert!(g.app.frame(SECOND_NS).is_none(), "nothing to repaint");
    assert!(g.app.take_accessibility_change(), "a reveal");
    let update = consumer.take(&mut g.app);
    let (revealed_id, n) = node_of(&g.app, &update, g.e);
    assert_eq!((n.role(), n.value()), (AkRole::TextInput, Some("hunter2")));
    assert_eq!(revealed_id, masked_id, "a reveal keeps the node");
    // The copy of a revealed secret is wiped, a plain buffer's under a secret kind too.
    let shown = g.app.a11y_field(g.e).expect("a live text input");
    assert!(!shown.masked && shown.secret);
    drop(shown);
    g.app
        .update(|| g.kind.set(InputKind::Secret { revealed: false }));
    assert!(g.app.take_accessibility_change(), "masked again");
    let mut updated = Updated::default();
    let update = consumer.take_with(&mut g.app, &mut updated);
    let (id, n) = node_of(&g.app, &update, g.e);
    assert_eq!(n.role(), AkRole::PasswordInput);
    assert_ne!(id, revealed_id);
    assert!(
        updated.0.iter().all(|s| !s.contains("hunter")),
        "{:?}",
        updated.0
    );
    assert!(!click(&mut g.app, revealed_id));
    assert!(!format!("{update:?}").contains("hunter2"));
    // The kind alone, with no secret in it, changes the role.
    g.app.update(|| g.kind.set(InputKind::Email));
    assert!(g.app.take_accessibility_change(), "a kind");
    let update = tree_of(&mut g.app);
    assert_eq!(node_of(&g.app, &update, g.e).1.role(), AkRole::EmailInput);
    assert!(!g.app.a11y_field(g.e).expect("a live text input").secret);

    // Masked while off the tree (hidden): it comes back on new nodes all the same.
    let mut h = field(
        secret("hunter2"),
        InputKind::Secret { revealed: true },
        true,
        wide(200.0),
    );
    let e = h.e;
    let hide = h.app.with_cx(|cx| {
        let hide = signal(false);
        cx.bind_semantics(e, move || Semantics {
            hidden: hide.get(),
            ..Semantics::default()
        });
        hide
    });
    let mut consumer = Consumer::default();
    let update = consumer.take(&mut h.app);
    let (shown_id, n) = node_of(&h.app, &update, e);
    assert_eq!(n.value(), Some("hunter2"));
    h.app.update(|| hide.set(true));
    let update = consumer.take(&mut h.app);
    assert!(!has_node(&h.app, &update, e));
    h.app
        .update(|| h.kind.set(InputKind::Secret { revealed: false }));
    assert!(h.app.frame(SECOND_NS).is_some());
    let update = consumer.take(&mut h.app);
    assert!(!has_node(&h.app, &update, e));
    h.app.update(|| hide.set(false));
    let mut updated = Updated::default();
    let update = consumer.take_with(&mut h.app, &mut updated);
    let (id, n) = node_of(&h.app, &update, e);
    assert_ne!(id, shown_id);
    assert_eq!(n.value(), Some("•••••••"));
    assert!(
        updated.0.iter().all(|s| !s.contains("hunter")),
        "{:?}",
        updated.0
    );
    assert!(!format!("{update:?}").contains("hunter"));
}

#[test]
fn roles_follow_the_kind() {
    for (kind, role) in [
        (InputKind::Text, AkRole::TextInput),
        (InputKind::Multiline, AkRole::MultilineTextInput),
        (InputKind::Email, AkRole::EmailInput),
        (InputKind::Url, AkRole::UrlInput),
        (InputKind::Number, AkRole::NumberInput),
        (InputKind::Secret { revealed: false }, AkRole::PasswordInput),
        (InputKind::Secret { revealed: true }, AkRole::TextInput),
    ] {
        let mut f = field(EditBuffer::new("12"), kind, true, wide(200.0));
        let update = tree_of(&mut f.app);
        assert_eq!(node_of(&f.app, &update, f.e).1.role(), role, "{kind:?}");
    }
}

#[test]
fn font_scale_three_relayouts_runs() {
    let text = "one two three four five";
    let mut f = field(
        EditBuffer::new(text),
        InputKind::Multiline,
        false,
        wide(300.0),
    );
    let update = tree_of(&mut f.app);
    let n = node_of(&f.app, &update, f.e).1;
    let before = runs_of(&update, n).len();
    assert_eq!(before, 1);

    f.app.set_font_scale(3.0);
    assert!(f.app.frame(SECOND_NS).is_some());
    assert!(f.app.take_accessibility_change());
    let update = tree_of(&mut f.app);
    let n = node_of(&f.app, &update, f.e).1;
    let after = runs_of(&update, n);
    assert!(after.len() > before, "{} runs", after.len());
    assert_eq!(run_values(&after).concat(), text);
    // 60 dp lines now (16 × 1.25 × 3), one per run, filling the field.
    let field_box = painted(&f.app, f.e);
    for (i, (_, run)) in after.iter().enumerate() {
        let r = run.bounds().unwrap();
        let top = field_box.y0 + 60.0 * i as f64;
        assert!(
            (r.y0 - top).abs() < 1e-3 && (r.y1 - (top + 60.0)).abs() < 1e-3,
            "{r:?}"
        );
    }
    assert!((field_box.y1 - field_box.y0 - 60.0 * after.len() as f64).abs() < 1e-3);
}

#[test]
fn emoji_and_long_graphemes_fit_u8() {
    const THUMB: &str = "\u{1F44D}\u{1F3FD}";
    // One grapheme of 301 bytes: too long for one `u8` length.
    let long = format!("e{}", "\u{301}".repeat(150));
    assert_eq!(EditBuffer::new(&long).grapheme_indices().count(), 1);
    let text = format!("{THUMB}x{long}y");

    let mut f = field(EditBuffer::new(&text), InputKind::Text, false, wide(390.0));
    let update = tree_of(&mut f.app);
    let (id, n) = node_of(&f.app, &update, f.e);
    let runs = runs_of(&update, n);
    assert_eq!(runs.len(), 1);
    let mut lengths = vec![8, 1, 1];
    lengths.extend([2; 150]);
    lengths.push(1);
    assert_eq!(runs[0].1.character_lengths(), lengths);
    assert_eq!(
        lengths.iter().map(|&l| usize::from(l)).sum::<usize>(),
        text.len()
    );
    // The caret at the end is after all 154 characters.
    assert_eq!(
        n.text_selection().map(|s| s.focus),
        Some(at(runs[0].0, 154))
    );
    let (_, all, _) = read_back(&update, id);
    assert_eq!(all, text);

    // Masked, the long grapheme is one bullet like any other.
    let mut f = field(
        secret(&text),
        InputKind::Secret { revealed: false },
        true,
        wide(390.0),
    );
    let update = tree_of(&mut f.app);
    let (id, n) = node_of(&f.app, &update, f.e);
    let runs = runs_of(&update, n);
    assert_eq!(runs[0].1.character_lengths(), [3, 3, 3, 3]);
    assert_eq!(n.text_selection().map(|s| s.focus), Some(at(runs[0].0, 4)));
    assert_eq!(read_back(&update, id).1, "••••");
}

#[test]
fn hard_breaks_end_their_runs() {
    let mut f = field(
        EditBuffer::new("ab\ncd\r\n"),
        InputKind::Multiline,
        false,
        wide(300.0),
    );
    let update = tree_of(&mut f.app);
    let (id, n) = node_of(&f.app, &update, f.e);
    let runs = runs_of(&update, n);
    // A break ends its line's run, as one character; a caret after the last break has an
    // empty line of its own.
    assert_eq!(run_values(&runs), ["ab\n", "cd\r\n", ""]);
    assert_eq!(runs[1].1.character_lengths(), [1, 1, 2]);
    assert!(runs[2].1.character_lengths().is_empty());
    assert_eq!(read_back(&update, id).1, "ab\ncd\r\n");
    let caret = |f: &mut Field, byte: usize, now: i64| {
        f.app.update(|| f.buffer.update(|b| b.set_caret(byte)));
        f.app.frame(now);
        let update = tree_of(&mut f.app);
        let n = node_of(&f.app, &update, f.e).1;
        n.text_selection().expect("a selection").focus
    };
    // Before a break the caret is on it; after it, at the next line's start.
    assert_eq!(caret(&mut f, 2, SECOND_NS), at(runs[0].0, 2));
    assert_eq!(caret(&mut f, 3, 2 * SECOND_NS), at(runs[1].0, 0));
    assert_eq!(caret(&mut f, 5, 3 * SECOND_NS), at(runs[1].0, 2));
    assert_eq!(caret(&mut f, 7, 4 * SECOND_NS), at(runs[2].0, 0));
}

#[test]
fn empty_field_has_one_empty_run() {
    let mut f = field(EditBuffer::new(""), InputKind::Email, false, wide(200.0));
    let e = f.e;
    f.app.with_cx(|cx| {
        cx.bind_semantics(e, || Semantics {
            label: Some("Email".into()),
            ..Semantics::default()
        });
    });
    let update = tree_of(&mut f.app);
    let (id, n) = node_of(&f.app, &update, f.e);
    assert_eq!(n.role(), AkRole::EmailInput);
    // A text input's label is its placeholder, and its name too.
    assert_eq!((n.label(), n.placeholder()), (Some("Email"), Some("Email")));
    assert_eq!(n.value(), Some(""));
    let runs = runs_of(&update, n);
    assert_eq!(run_values(&runs), [""]);
    assert!(runs[0].1.character_lengths().is_empty());
    assert_eq!(
        n.text_selection().copied(),
        Some(TextSelection {
            anchor: at(runs[0].0, 0),
            focus: at(runs[0].0, 0),
        })
    );
    assert_eq!(
        read_back(&update, id),
        (Some(String::new()), String::new(), Some(String::new()))
    );
}

#[test]
fn long_line_runs_share_a_line() {
    let text = "word ".repeat(120);
    let (mut app, [field, ..], _) = scrolled_field(&text, false, 0.0);
    let update = tree_of(&mut app);
    let (id, n) = node_of(&app, &update, field);
    let runs = runs_of(&update, n);
    // 600 characters on one line: cut at 255, so every index fits a word start's `u8`.
    let counts: Vec<usize> = runs
        .iter()
        .map(|(_, r)| r.character_lengths().len())
        .collect();
    assert_eq!(counts, [255, 255, 90]);
    assert_eq!(run_values(&runs).concat(), text);
    let starts: Vec<u8> = (0..51).map(|i| i * 5).collect();
    assert_eq!(runs[0].1.word_starts(), starts);
    assert_eq!(runs[1].1.word_starts(), starts);
    assert_eq!(runs[2].1.word_starts(), &starts[..18]);
    assert!(runs[0].1.previous_on_line().is_none());
    assert_eq!(runs[0].1.next_on_line(), Some(runs[1].0));
    assert_eq!(runs[1].1.previous_on_line(), Some(runs[0].0));
    assert_eq!(runs[1].1.next_on_line(), Some(runs[2].0));
    assert_eq!(runs[2].1.previous_on_line(), Some(runs[1].0));
    assert!(runs[2].1.next_on_line().is_none());
    assert_eq!(n.text_selection().map(|s| s.focus), Some(at(runs[2].0, 90)));
    assert_eq!(app.a11y_key(runs[2].0), Some((field, Part::TextLine(2))));

    // One line to a consumer: its end is the text's end.
    let tree = accesskit_consumer::Tree::new(update.clone(), false);
    let node = find(tree.state().root(), id).expect("in the tree");
    let start = node.document_range().start();
    assert!(start.forward_to_line_end().is_document_end());
    assert_eq!(node.document_range().text(), text);
}

#[test]
fn long_line_cut_mid_word_keeps_its_words() {
    // Words of 8 characters: the cut at 255 falls inside the word that starts at 248.
    let text = "abcdefg ".repeat(80);
    let mut f = field(
        EditBuffer::new(&text),
        InputKind::Text,
        false,
        wide(20_000.0),
    );
    let update = tree_of(&mut f.app);
    let (id, n) = node_of(&f.app, &update, f.e);
    let runs = runs_of(&update, n);
    assert_eq!(runs.len(), 3);
    assert_eq!(runs[0].1.word_starts().last(), Some(&248));
    // The cut is no word start: the next word starts at 256, character 1 of run 1.
    assert_eq!(runs[1].1.word_starts().first(), Some(&1));
    assert!(!runs[1].1.word_starts().contains(&0));

    let tree = accesskit_consumer::Tree::new(update.clone(), false);
    let node = find(tree.state().root(), id).expect("in the tree");
    let second = node
        .text_position_from_global_usv_index(256)
        .expect("in the text");
    assert_eq!(second.inner_node().locate().0, runs[1].0);
    let back = second.backward_to_word_start();
    assert_eq!(back.inner_node().locate().0, runs[0].0);
    assert_eq!(back.to_global_usv_index(), 248, "run 0's last word start");
    let forward = back.forward_to_word_start();
    assert_eq!(forward.inner_node().locate().0, runs[1].0);
    assert_eq!(
        forward.to_global_usv_index(),
        256,
        "run 1's first word start"
    );
}

#[test]
fn edit_before_its_paint_gives_one_whole_run() {
    let mut f = field(
        EditBuffer::new("hello world"),
        InputKind::Multiline,
        false,
        wide(60.0),
    );
    f.app
        .update(|| f.buffer.update(|b| b.set_text("hello there world")));
    // Asked before the frame: the paint's lines are of the old text.
    assert!(!f.app.take_accessibility_change(), "waits for the paint");
    let update = tree_of(&mut f.app);
    let (id, n) = node_of(&f.app, &update, f.e);
    assert_eq!(n.value(), Some("hello there world"));
    let runs = runs_of(&update, n);
    assert_eq!(run_values(&runs), ["hello there world"]);
    assert_eq!(runs[0].1.bounds(), n.bounds(), "the field's box");
    assert_eq!(read_back(&update, id).1, "hello there world");

    assert!(f.app.frame(SECOND_NS).is_some());
    assert!(f.app.take_accessibility_change());
    let update = tree_of(&mut f.app);
    let n = node_of(&f.app, &update, f.e).1;
    assert_eq!(runs_of(&update, n).len(), 3, "one per line again");
}

#[test]
fn positions_map_both_ways() {
    const THUMB: &str = "\u{1F44D}\u{1F3FD}";
    let long = format!("e{}", "\u{301}".repeat(150));
    let wrapped = format!("ab {THUMB} cd\nef{long} gh ij kl mn op\r\n");
    for (text, kind, mask) in [
        (wrapped.as_str(), InputKind::Multiline, false),
        (
            wrapped.as_str(),
            InputKind::Secret { revealed: false },
            true,
        ),
        // Masked by its config only: the paint's lines are of the text itself.
        (
            wrapped.as_str(),
            InputKind::Secret { revealed: false },
            false,
        ),
        ("", InputKind::Text, false),
    ] {
        let f = field(EditBuffer::new(text), kind, mask, wide(60.0));
        let field = f.app.a11y_field(f.e).expect("a live text input");
        let runs = &field.runs;
        let b = EditBuffer::new(text);
        let mut bytes: Vec<usize> = b.grapheme_indices().map(|(i, _)| i).collect();
        bytes.push(text.len());
        let mut last = (0, 0);
        for byte in bytes {
            let at = runs.a11y_text_position(byte);
            assert!(at >= last, "{text:?}: {byte} at {at:?} is before {last:?}");
            assert_eq!(
                runs.a11y_text_byte(at.0, at.1),
                Some(byte),
                "{text:?} {kind:?}"
            );
            last = at;
        }
        let end = u32::try_from(runs.runs.len() - 1).expect("few runs");
        assert_eq!(runs.a11y_text_position(text.len() + 9), last, "clamped");
        assert_eq!(runs.a11y_text_byte(end, 9_999), Some(text.len()));
        assert_eq!(runs.a11y_text_byte(end + 1, 0), None);
    }
}

#[test]
fn text_change_behind_same_bullets_marks_the_tree() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let e = cx.text(String::new, style);
            cx.bind_layout(e, || wide(200.0));
            let buffer = signal(EditBuffer::new("abc"));
            // The editor always paints bullets, the config says the text shows.
            let editable = cx.editable(e, buffer, || true, || false, colors);
            cx.text_input(
                e,
                TextInputConfig::new(editable, buffer, || {
                    config(InputKind::Secret { revealed: true })
                }),
            );
            cx.set_children(root, &[e]);
            o.set(Some((e, buffer)));
            root
        }
    });
    let (e, buffer) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.take_accessibility_change());
    let update = tree_of(&mut app);
    assert_eq!(node_of(&app, &update, e).1.value(), Some("abc"));

    app.update(|| buffer.update(|b| b.set_text("abd")));
    assert!(
        app.frame(SECOND_NS).is_none(),
        "the same bullets: nothing repaints"
    );
    assert!(app.take_accessibility_change());
    let update = tree_of(&mut app);
    let n = node_of(&app, &update, e).1;
    assert_eq!(n.value(), Some("abd"));
    assert_eq!(run_values(&runs_of(&update, n)), ["abd"]);
}

#[test]
fn an_unchanged_text_is_not_read_again() {
    let cuts = || crate::editable::RUNS_CUT.with(Cell::get);
    let mut f = field(
        EditBuffer::new("hello world"),
        InputKind::Text,
        false,
        wide(200.0),
    );
    let first = tree_of(&mut f.app);
    let n = cuts();
    // Built again with nothing changed: the same tree, from the kept runs.
    let again = tree_of(&mut f.app);
    assert_eq!(cuts(), n, "no second read");
    assert_eq!(format!("{first:?}"), format!("{again:?}"));
    // A caret move alone keeps the runs too; the selection follows.
    f.app.update(|| f.buffer.update(|b| b.set_caret(5)));
    assert!(f.app.frame(SECOND_NS).is_some());
    let moved = tree_of(&mut f.app);
    assert_eq!(cuts(), n, "a caret move reads nothing");
    let (_, node) = node_of(&f.app, &moved, f.e);
    let runs = runs_of(&moved, node);
    assert_eq!(
        node.text_selection().map(|s| s.focus),
        Some(TextPosition {
            node: runs[0].0,
            character_index: 5
        })
    );
    // An edit is read again, once.
    f.app.update(|| f.buffer.update(|b| b.insert("!")));
    assert!(f.app.frame(2 * SECOND_NS).is_some());
    let edited = tree_of(&mut f.app);
    assert_eq!(cuts(), n + 1);
    assert_eq!(
        node_of(&f.app, &edited, f.e).1.value(),
        Some("hello! world")
    );
    tree_of(&mut f.app);
    assert_eq!(cuts(), n + 1);

    // A shown secret is never kept: it is read each time, and wiped after.
    let mut g = field(
        secret("hunter2"),
        InputKind::Secret { revealed: true },
        false,
        wide(200.0),
    );
    tree_of(&mut g.app);
    let n = cuts();
    tree_of(&mut g.app);
    assert_eq!(cuts(), n + 1, "read again");
    assert!(g.app.a11y_cache_is_empty(), "nothing of it kept");
}

#[test]
fn dead_buffer_of_revealed_secret_leaves_no_text() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let e = cx.text(String::new, style);
            cx.bind_layout(e, || wide(200.0));
            // The buffer lives in a scope of its own, which goes before the element does.
            let owner = crate::create_scope(None);
            let buffer = owner.run(|| signal(secret("hunter2")));
            let editable = cx.editable(e, buffer, || false, || false, colors);
            cx.text_input(
                e,
                TextInputConfig::new(editable, buffer, || {
                    config(InputKind::Secret { revealed: true })
                }),
            );
            cx.set_children(root, &[e]);
            o.set(Some((e, owner)));
            root
        }
    });
    let (e, owner) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let mut consumer = Consumer::default();
    let update = consumer.take(&mut app);
    let (shown, n) = node_of(&app, &update, e);
    assert_eq!((n.role(), n.value()), (AkRole::TextInput, Some("hunter2")));

    // The buffer goes while the element stays painted: the node it had, which held the
    // text, goes too, so no update reports that text as an old value.
    app.update(|| owner.dispose());
    app.repaint_all();
    assert!(app.frame(SECOND_NS).is_some());
    let mut updated = Updated::default();
    let update = consumer.take_with(&mut app, &mut updated);
    assert!(
        updated.0.iter().all(|s| !s.contains("hunter")),
        "{:?}",
        updated.0
    );
    assert!(!update.nodes.iter().any(|(id, _)| *id == shown));
    assert!(!format!("{update:?}").contains("hunter"));
}

#[test]
fn text_input_watches_from_its_elements_scope() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let e = cx.text(String::new, style);
            cx.bind_layout(e, || wide(200.0));
            let buffer = signal(EditBuffer::new("abc"));
            let kind = signal(InputKind::Text);
            let editable = cx.editable(e, buffer, || false, || false, colors);
            let config =
                |editable| TextInputConfig::new(editable, buffer, move || config(kind.get()));
            // Registered from a scope that goes before the element does.
            let brief = crate::create_scope(None);
            brief.run(|| cx.text_input(e, config(editable)));
            brief.dispose();
            cx.set_children(root, &[e]);
            // And on an element that is gone: nothing is left watching.
            let gone = crate::create_scope(None);
            let dead = gone.run(|| cx.text(String::new, style));
            gone.dispose();
            o.set(Some((kind, dead, buffer, editable)));
            root
        }
    });
    let (kind, dead, buffer, editable) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.take_accessibility_change());

    app.update(|| kind.set(InputKind::Email));
    assert!(app.take_accessibility_change(), "the kind is still watched");

    let before = app.live_reactive_nodes();
    app.with_cx(|cx| {
        cx.text_input(
            dead,
            TextInputConfig::new(editable, buffer, || config(InputKind::Text)),
        );
    });
    assert_eq!(
        app.live_reactive_nodes(),
        before,
        "no effect for a dead element"
    );
}

/// A field built as the field widget builds one: the text input on an outer box, the
/// editor inside a clipping viewport that scrolls it by `scroll` (down, or sideways in one
/// line).
fn scrolled_field(text: &str, multiline: bool, scroll: f32) -> (App, [ElementId; 3], Editable) {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let text = text.to_owned();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let field = cx.element();
            cx.bind_layout(field, || sized(60.0, 40.0));
            let viewport = cx.element();
            // A row never limits its child's width, so one line never wraps.
            cx.bind_layout(viewport, move || LayoutStyle {
                direction: if multiline {
                    Direction::Column
                } else {
                    Direction::Row
                },
                grow: 1.0,
                shrink: 1.0,
                min_width: Dimension::Dp(0.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(viewport, || Visual::default().clip(true));
            cx.bind_transform(viewport, move || {
                if multiline {
                    Transform::translate(0.0, -scroll)
                } else {
                    Transform::translate(-scroll, 0.0)
                }
            });
            let editor = cx.text(String::new, style);
            cx.bind_layout(editor, || LayoutStyle {
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            let buffer = signal(EditBuffer::new(&text));
            let editable = cx.editable(editor, buffer, || false, || false, colors);
            let kind = if multiline {
                InputKind::Multiline
            } else {
                InputKind::Text
            };
            cx.text_input(
                field,
                TextInputConfig::new(editable, buffer, move || config(kind)),
            );
            cx.set_children(viewport, &[editor]);
            cx.set_children(field, &[viewport]);
            cx.set_children(root, &[field]);
            o.set(Some(([field, viewport, editor], editable)));
            root
        }
    });
    let (ids, editable) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    (app, ids, editable)
}

#[test]
fn scrolled_out_lines_stay_with_an_empty_box() {
    let text = "one two three four five six";
    let (mut app, [field, viewport, editor], _) = scrolled_field(text, true, 20.0);
    let update = tree_of(&mut app);
    let (id, n) = node_of(&app, &update, field);
    assert_eq!(n.role(), AkRole::MultilineTextInput);
    // The editor's node is the runs: it has none of its own.
    assert!(!has_node(&app, &update, editor));
    assert!(has_node(&app, &update, viewport));
    let runs = runs_of(&update, n);
    assert!(runs.len() >= 4, "{:?}", run_values(&runs));
    assert_eq!(run_values(&runs).concat(), text);
    let view = painted(&app, field);
    // Line 0 is scrolled out above: still there, with an empty box at the view's top.
    let r0 = runs[0].1.bounds().unwrap();
    assert_eq!((r0.y0, r0.y1), (view.y0, view.y0));
    // Lines 1 and 2 show, 20 dp each.
    let r1 = runs[1].1.bounds().unwrap();
    let r2 = runs[2].1.bounds().unwrap();
    assert_eq!(
        (r1.y0, r1.y1, r2.y0, r2.y1),
        (view.y0, view.y0 + 20.0, view.y0 + 20.0, view.y1)
    );
    // The rest is below the view: empty boxes at its bottom.
    for (_, run) in &runs[3..] {
        let r = run.bounds().unwrap();
        assert_eq!((r.y0, r.y1), (view.y1, view.y1));
    }
    assert_eq!(read_back(&update, id).1, text);

    // One line, scrolled 30 dp sideways: its box is what shows of it.
    let (mut app, [field, ..], editable) = scrolled_field("hello wor", false, 30.0);
    let width = app.update(|| editable.geometry().get_untracked().content_width);
    assert!(width > 30.0 && width < 90.0, "{width}");
    let update = tree_of(&mut app);
    let n = node_of(&app, &update, field).1;
    let r = runs_of(&update, n)[0].1.bounds().unwrap();
    let view = painted(&app, field);
    assert_eq!(r.x0, view.x0);
    assert!(
        (r.x1 - (view.x0 + f64::from(width) - 30.0)).abs() < 1e-3,
        "{r:?}"
    );
    assert_eq!((r.y0, r.y1), (view.y0, view.y0 + 20.0));
}

#[test]
fn changed_only_after_a_change() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let on = signal(false);
            let words = signal("a");
            let switch = cx.element();
            cx.bind_layout(switch, || sized(40.0, 20.0));
            cx.bind_semantics(switch, move || Semantics {
                role: Role::Switch,
                toggled: Some(on.get()),
                ..Semantics::default()
            });
            let text = cx.text(move || words.get().into(), style);
            cx.set_children(root, &[switch, text]);
            o.set(Some((switch, on, words)));
            root
        }
    });
    let (switch, on, words) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(!app.take_accessibility_change(), "not painted yet");
    assert!(app.frame(0).is_some());
    assert!(app.take_accessibility_change(), "the first tree");
    assert!(!app.take_accessibility_change(), "reported once");

    // Nothing changed.
    assert!(app.frame(SECOND_NS).is_none());
    assert!(!app.take_accessibility_change());

    // A semantics change runs no frame: it is reported at once.
    app.update(|| on.set(true));
    assert!(app.frame(2 * SECOND_NS).is_none());
    assert!(app.take_accessibility_change());
    assert!(!app.take_accessibility_change());
    let update = tree_of(&mut app);
    assert_eq!(
        node_of(&app, &update, switch).1.toggled(),
        Some(Toggled::True)
    );

    // A layout change waits for its paint.
    app.update(|| words.set("a much longer line"));
    assert!(
        !app.take_accessibility_change(),
        "the boxes are out of date"
    );
    assert!(app.frame(3 * SECOND_NS).is_some());
    assert!(app.take_accessibility_change());
    assert!(!app.take_accessibility_change());
    assert!(values(&tree_of(&mut app)).contains(&"a much longer line"));

    // The theme's clear colour alone (no binding here reads `dark`) is a repaint with
    // nothing a service sees.
    app.set_system_dark(true);
    assert!(app.frame(4 * SECOND_NS).is_some());
    assert!(!app.take_accessibility_change());
}

#[test]
fn repaints_that_move_nothing_are_no_change() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let shade = signal(Rgba(0, 0, 0, 255));
            let clip = signal(false);
            let blur = signal(4.0_f32);
            let shadow_ink = signal(INK);
            let card = cx.element();
            cx.bind_layout(card, || sized(200.0, 40.0));
            cx.bind_visual(card, move || {
                Visual::default()
                    .background(shade.get())
                    .clip(clip.get())
                    .shadow(ShadowStyle {
                        dy: 2.0,
                        blur: blur.get(),
                        color: shadow_ink.get(),
                    })
            });
            let scroll = signal(0.0_f32);
            let scroller = cx.element();
            cx.bind_layout(scroller, || sized(200.0, 100.0));
            cx.bind_visual(scroller, || Visual::default().clip(true));
            cx.bind_transform(scroller, move || Transform::translate(0.0, -scroll.get()));
            let field = cx.text(String::new, style);
            cx.bind_layout(field, || sized(200.0, 40.0));
            let buffer = signal(EditBuffer::new("hello"));
            let blink = signal(true);
            let caret = signal(INK);
            cx.editable(
                field,
                buffer,
                || false,
                move || blink.get(),
                move || EditColors {
                    caret: caret.get(),
                    selection: INK,
                    composing: INK,
                },
            );
            cx.set_children(scroller, &[field]);
            cx.set_children(root, &[card, scroller]);
            o.set(Some((
                field,
                (shade, clip, blur, shadow_ink),
                scroll,
                buffer,
                blink,
                caret,
            )));
            root
        }
    });
    let (field, (shade, clip, blur, shadow_ink), scroll, buffer, blink, caret) =
        out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.take_accessibility_change());
    let mut now = 0;
    let mut frame = |app: &mut App| {
        now += SECOND_NS;
        assert!(app.frame(now).is_some(), "a repaint");
    };

    // Repaints a service cannot see: a caret blink, a caret colour, a background.
    for _ in 0..2 {
        app.update(|| blink.set(!blink.get_untracked()));
        frame(&mut app);
        assert!(!app.take_accessibility_change(), "a caret blink");
    }
    app.update(|| caret.set(Rgba(255, 0, 0, 255)));
    frame(&mut app);
    assert!(!app.take_accessibility_change(), "a caret colour");
    app.update(|| shade.set(Rgba(0, 0, 255, 255)));
    frame(&mut app);
    assert!(!app.take_accessibility_change(), "a background");
    // A theme switch or a colour animation recolours shadows every frame.
    app.update(|| shadow_ink.set(Rgba(0, 0, 0, 128)));
    frame(&mut app);
    assert!(!app.take_accessibility_change(), "a shadow's colour");

    // Changes it can: the selection, a scroll (bounds move), a clip.
    app.update(|| buffer.update(|b| b.select(0, 5)));
    frame(&mut app);
    assert!(app.take_accessibility_change(), "a selection");
    // The same range, the other way round: the caret (the selection's moving end) moves.
    app.update(|| buffer.update(|b| b.select(5, 0)));
    frame(&mut app);
    assert!(app.take_accessibility_change(), "a reversed selection");
    // A wider shadow reaches further, which can change what is culled.
    app.update(|| blur.set(40.0));
    frame(&mut app);
    assert!(app.take_accessibility_change(), "a shadow's reach");
    app.update(|| scroll.set(10.0));
    frame(&mut app);
    assert!(app.take_accessibility_change(), "a scroll");
    let update = tree_of(&mut app);
    assert_eq!(
        node_of(&app, &update, field).1.bounds().map(|r| r.y0),
        Some(40.0),
        "the scrolled field's visible box starts at the clip"
    );
    app.update(|| clip.set(true));
    frame(&mut app);
    assert!(app.take_accessibility_change(), "a clip");
}

#[test]
fn faded_out_is_hidden() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let faded = signal(1.0_f32);
            let child = cx.text(|| "child".into(), style);
            cx.bind_visual(child, move || Visual::default().opacity(faded.get()));
            let parent_fade = signal(1.0_f32);
            let parent = cx.element();
            cx.bind_visual(parent, move || Visual::default().opacity(parent_fade.get()));
            let inner = cx.text(|| "inner".into(), style);
            cx.set_children(parent, &[inner]);
            cx.set_children(root, &[child, parent]);
            o.set(Some(((child, faded), (parent, parent_fade, inner))));
            root
        }
    });
    let ((child, faded), (parent, parent_fade, inner)) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.take_accessibility_change());
    let mut now = 0;
    let mut frame = |app: &mut App| {
        now += SECOND_NS;
        assert!(app.frame(now).is_some(), "a repaint");
    };

    // Half faded: still seen, and no change.
    app.update(|| faded.set(0.5));
    frame(&mut app);
    assert!(!app.take_accessibility_change(), "1 to 0.5");
    let update = tree_of(&mut app);
    assert!(has_node(&app, &update, child));

    // Faded out: still painted (and hit), but no service may reach it.
    app.update(|| faded.set(0.0));
    frame(&mut app);
    assert!(app.take_accessibility_change(), "0.5 to 0");
    assert!(app.hit_box(child).is_some());
    let update = tree_of(&mut app);
    assert!(!has_node(&app, &update, child));
    assert!(!values(&update).contains(&"child"));

    app.update(|| faded.set(1.0));
    frame(&mut app);
    assert!(app.take_accessibility_change(), "0 to 1");
    let update = tree_of(&mut app);
    assert!(has_node(&app, &update, child));

    // An ancestor faded out takes its subtree with it.
    app.update(|| parent_fade.set(0.0));
    frame(&mut app);
    assert!(app.take_accessibility_change());
    assert!(app.hit_box(inner).is_some());
    let update = tree_of(&mut app);
    assert!(!has_node(&app, &update, parent));
    assert!(!has_node(&app, &update, inner));
    assert!(!values(&update).contains(&"inner"));
    assert!(has_node(&app, &update, child));
}

// ---- actions ------------------------------------------------------------------------

/// Sends `action` on `node`, as a platform adapter does.
fn act(app: &mut App, action: Action, node: NodeId, data: Option<ActionData>) -> bool {
    app.accessibility_action(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data,
    })
}

fn click(app: &mut App, node: NodeId) -> bool {
    act(app, Action::Click, node, None)
}

/// Clicks `e`'s node from the last build.
fn click_on(app: &mut App, e: ElementId) -> bool {
    let id = id_of(app, e);
    click(app, id)
}

/// `e`'s node id from the last build; panics when it has none.
fn id_of(app: &App, e: ElementId) -> NodeId {
    app.a11y_node(e).expect("the element has a node id")
}

/// A log the handlers below write to.
type Log = Rc<RefCell<Vec<String>>>;

fn says(log: &Log, s: &'static str) -> impl FnMut() + 'static {
    let log = log.clone();
    move || log.borrow_mut().push(s.to_owned())
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

/// A one-line text input of `text`, 200 × 40 dp, that is its own editor.
fn text_field(cx: &mut BuildCx, text: EditBuffer) -> (ElementId, Signal<EditBuffer>) {
    let e = cx.text(String::new, style);
    cx.bind_layout(e, || sized(200.0, 40.0));
    let buffer = signal(text);
    let editable = cx.editable(e, buffer, || false, || false, colors);
    cx.text_input(
        e,
        TextInputConfig::new(editable, buffer, || config(InputKind::Text)),
    );
    (e, buffer)
}

fn selection(app: &mut App, buffer: Signal<EditBuffer>) -> (usize, usize) {
    app.update(|| buffer.with(|b| (b.anchor(), b.focus())))
}

/// The kinds of `requests`, without their data.
fn kinds(requests: &[PlatformRequest]) -> Vec<&'static str> {
    requests
        .iter()
        .map(|r| match r {
            PlatformRequest::StartInput { .. } => "StartInput",
            PlatformRequest::ShowKeyboard => "ShowKeyboard",
            PlatformRequest::HideKeyboard => "HideKeyboard",
            PlatformRequest::SelectionChanged(_) => "SelectionChanged",
            _ => "other",
        })
        .collect()
}

#[test]
fn click_runs_tap_or_activate() {
    let log: Log = Rc::default();
    let out = Rc::new(Cell::new(None));
    let (o, l) = (out.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let tap = cx.element();
            cx.bind_layout(tap, || sized(40.0, 20.0));
            cx.on_tap(tap, says(&l, "tap"));
            let tap_at = cx.element();
            cx.bind_layout(tap_at, || sized(40.0, 20.0));
            let at = l.clone();
            cx.on_tap_at(tap_at, move |x, y| {
                at.borrow_mut().push(format!("tap at {x} {y}"));
            });
            let both = cx.element();
            cx.bind_layout(both, || sized(40.0, 20.0));
            cx.on_tap(both, says(&l, "both: tap"));
            cx.on_activate(both, says(&l, "both: activate"));
            let row = cx.element();
            cx.bind_layout(row, || sized(200.0, 48.0));
            cx.accessibility_action(row, || "Archive".into(), says(&l, "archive"));
            let label = cx.text(|| "plain".into(), style);
            let mut at_one = EditBuffer::new("hello");
            at_one.set_caret(1);
            let (plain, plain_buffer) = text_field(cx, at_one);
            let (activated, _) = text_field(cx, EditBuffer::new("x"));
            cx.on_activate(activated, says(&l, "field: activate"));
            cx.set_children(root, &[tap, tap_at, both, row, label, plain, activated]);
            let focus = cx.env().focus;
            o.set(Some((
                [tap, tap_at, both, row, label, plain, activated],
                plain_buffer,
                focus,
            )));
            root
        }
    });
    let ([tap, tap_at, both, row, label, plain, activated], plain_buffer, focus) =
        out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);

    assert!(click_on(&mut app, tap));
    assert_eq!(take(&log), ["tap"]);
    // A point handler gets the middle of the box, in its local dp.
    assert!(click_on(&mut app, tap_at));
    assert_eq!(take(&log), ["tap at 20 10"]);
    assert!(click_on(&mut app, both));
    assert_eq!(
        take(&log),
        ["both: activate"],
        "on_activate instead of the tap"
    );

    // An extra action is its own button; the row has nothing a click could run.
    let (row_id, row_node) = node_of(&app, &update, row);
    let archive = row_node.children()[0];
    assert!(click(&mut app, archive));
    assert_eq!(take(&log), ["archive"]);
    assert!(!click(&mut app, row_id));
    assert!(!click_on(&mut app, label));
    assert!(take(&log).is_empty());
    assert!(app.take_requests().is_empty());

    // A text input with no `on_activate` takes the focus and starts the keyboard, with
    // its caret where it was (a tap at its middle would move it).
    assert!(click_on(&mut app, plain));
    assert_eq!(app.update(|| focus.get()), Some(plain));
    assert_eq!(kinds(&app.take_requests()), ["StartInput", "ShowKeyboard"]);
    assert_eq!(selection(&mut app, plain_buffer), (1, 1));
    // With one, that runs instead.
    assert!(click_on(&mut app, activated));
    assert_eq!(take(&log), ["field: activate"]);
    assert_eq!(app.update(|| focus.get()), Some(plain));
    assert!(app.take_requests().is_empty());
}

#[test]
fn focus_action_focuses_a_button_and_a_field() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let button = cx.element();
            cx.bind_layout(button, || sized(40.0, 20.0));
            cx.on_tap(button, || {});
            let (field, _) = text_field(cx, EditBuffer::new("hello"));
            let label = cx.text(|| "plain".into(), style);
            cx.set_children(root, &[button, field, label]);
            o.set(Some((button, field, label, cx.env().focus)));
            root
        }
    });
    let (button, field, label, focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);
    let focus_on = |app: &mut App, e| {
        let id = id_of(app, e);
        act(app, Action::Focus, id, None)
    };

    assert!(focus_on(&mut app, button));
    assert_eq!(app.update(|| focus.get()), Some(button));
    assert!(app.take_requests().is_empty(), "no keyboard for a button");
    assert_eq!(tree_of(&mut app).focus, id_of(&app, button));

    assert!(focus_on(&mut app, field));
    assert_eq!(app.input_target(), Some(field));
    assert_eq!(kinds(&app.take_requests()), ["StartInput", "ShowKeyboard"]);
    assert_eq!(tree_of(&mut app).focus, id_of(&app, field));
    // Focused already: the keyboard may have been closed, so it is shown again.
    assert!(focus_on(&mut app, field));
    assert_eq!(kinds(&app.take_requests()), ["ShowKeyboard"]);

    // Back to the button: the keyboard goes.
    assert!(focus_on(&mut app, button));
    assert_eq!(app.input_target(), None);
    assert_eq!(kinds(&app.take_requests()), ["HideKeyboard"]);

    // A text run is no element to focus, nor is a label: neither declares it.
    let run = runs_of(&update, node_of(&app, &update, field).1)[0].0;
    assert!(!act(&mut app, Action::Focus, run, None));
    let (label_id, n) = node_of(&app, &update, label);
    assert!(!n.supports_action(Action::Focus));
    assert!(
        node_of(&app, &update, button)
            .1
            .supports_action(Action::Focus)
    );
    assert!(!focus_on(&mut app, label));
    assert!(!act(&mut app, Action::Focus, label_id, None));
    assert_eq!(app.update(|| focus.get()), Some(button));
    assert!(app.take_requests().is_empty());
}

#[test]
fn scroll_action_reaches_nearest_scroller() {
    let log: Log = Rc::default();
    let out = Rc::new(Cell::new(None));
    let (o, l) = (out.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let outer = cx.element();
            let ol = l.clone();
            cx.on_scroll_page(outer, move |step| {
                ol.borrow_mut().push(format!("outer {step:?}"));
                true
            });
            let inner = cx.element();
            // A sideways scroller: its pan says which way it goes.
            cx.on_pan(inner, Axis::Horizontal, |_| {});
            let (il, at_end) = (l.clone(), signal(false));
            cx.on_scroll_page(inner, move |step| {
                il.borrow_mut().push(format!("inner {step:?}"));
                !at_end.get_untracked()
            });
            let leaf = cx.text(|| "leaf".into(), style);
            cx.set_children(inner, &[leaf]);
            let other = cx.text(|| "other".into(), style);
            cx.set_children(outer, &[inner, other]);
            let outside = cx.text(|| "outside".into(), style);
            cx.set_children(root, &[outer, outside]);
            o.set(Some(([outer, inner, leaf, other, outside], at_end)));
            root
        }
    });
    let ([outer, inner, leaf, other, outside], at_end) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);

    // The scrollers say which ways they go, so a service offers to scroll them.
    let (_, n) = node_of(&app, &update, outer);
    assert!(n.supports_action(Action::ScrollUp) && n.supports_action(Action::ScrollDown));
    assert!(!n.supports_action(Action::ScrollLeft) && !n.supports_action(Action::ScrollRight));
    let (_, n) = node_of(&app, &update, inner);
    assert!(n.supports_action(Action::ScrollLeft) && n.supports_action(Action::ScrollRight));
    assert!(!n.supports_action(Action::ScrollUp) && !n.supports_action(Action::ScrollDown));
    assert!(
        !node_of(&app, &update, leaf)
            .1
            .supports_action(Action::ScrollDown)
    );

    let page = Some(ActionData::ScrollUnit(ScrollUnit::Page));
    let scroll = |app: &mut App, action, e| {
        let id = id_of(app, e);
        act(app, action, id, page.clone())
    };
    for (action, step) in [
        (Action::ScrollDown, "Forward"),
        (Action::ScrollRight, "Forward"),
        (Action::ScrollUp, "Back"),
        (Action::ScrollLeft, "Back"),
    ] {
        assert!(scroll(&mut app, action, leaf), "{action:?}");
        assert_eq!(take(&log), [format!("inner {step}")]);
    }
    assert!(scroll(&mut app, Action::ScrollDown, other));
    assert!(scroll(&mut app, Action::ScrollUp, outer));
    assert_eq!(take(&log), ["outer Forward", "outer Back"]);
    // No data is a page too.
    let inner_id = id_of(&app, inner);
    assert!(act(&mut app, Action::ScrollDown, inner_id, None));
    assert_eq!(take(&log), ["inner Forward"]);

    // At its end the scroller does not move: nothing happened.
    app.update(|| at_end.set(true));
    assert!(!scroll(&mut app, Action::ScrollDown, leaf));
    assert_eq!(take(&log), ["inner Forward"]);

    // Only pages: an item's scroll is left to the platform.
    let item = Some(ActionData::ScrollUnit(ScrollUnit::Item));
    let leaf_id = id_of(&app, leaf);
    assert!(!act(&mut app, Action::ScrollDown, leaf_id, item));
    // No scroller above it.
    assert!(!scroll(&mut app, Action::ScrollDown, outside));
    assert!(take(&log).is_empty());
}

#[test]
fn set_selection_selects_text() {
    let select = |app: &mut App, field: ElementId, anchor: TextPosition, focus| {
        let data = ActionData::SetTextSelection(TextSelection { anchor, focus });
        let id = id_of(app, field);
        act(app, Action::SetTextSelection, id, Some(data))
    };
    // The runs of `field`'s node.
    let runs = |app: &mut App, field| {
        let update = tree_of(app);
        let runs = runs_of(&update, node_of(app, &update, field).1);
        runs.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
    };

    // Two wrapped lines, "hello " and "world": positions across both, either way round.
    let mut f = field(
        EditBuffer::new("hello world"),
        InputKind::Multiline,
        false,
        wide(60.0),
    );
    let r = runs(&mut f.app, f.e);
    assert_eq!(r.len(), 2);
    assert!(select(&mut f.app, f.e, at(r[0], 2), at(r[1], 3)));
    assert_eq!(selection(&mut f.app, f.buffer), (2, 9));
    assert!(select(&mut f.app, f.e, at(r[1], 5), at(r[0], 0)));
    assert_eq!(selection(&mut f.app, f.buffer), (11, 0));
    // An index past its run's end is the run's end.
    assert!(select(&mut f.app, f.e, at(r[0], 99), at(r[1], 9_999)));
    assert_eq!(selection(&mut f.app, f.buffer), (6, 11));

    // Refused, changing nothing: a position on the field's own node, on no node, and a
    // request with no selection or with other data.
    let own = id_of(&f.app, f.e);
    assert!(!select(&mut f.app, f.e, at(own, 0), at(r[0], 1)));
    assert!(!select(
        &mut f.app,
        f.e,
        at(r[0], 1),
        at(NodeId(999_999), 0)
    ));
    assert!(!act(&mut f.app, Action::SetTextSelection, own, None));
    let page = Some(ActionData::ScrollUnit(ScrollUnit::Page));
    assert!(!act(&mut f.app, Action::SetTextSelection, own, page));
    assert_eq!(selection(&mut f.app, f.buffer), (6, 11));

    // Positions name the runs of the tree the service holds: a relayout since (bigger
    // text, other lines) does not move where they land.
    f.app.set_font_scale(2.0);
    assert!(f.app.frame(SECOND_NS).is_some());
    let now = f.app.a11y_field(f.e).expect("a live text input");
    assert_ne!(now.runs.runs.len(), r.len(), "the lines changed");
    assert!(select(&mut f.app, f.e, at(r[0], 2), at(r[1], 3)));
    assert_eq!(selection(&mut f.app, f.buffer), (2, 9));
    // An edit since the build: they name text that is gone.
    f.app
        .update(|| f.buffer.update(|b| b.set_text("hello there world")));
    let edited = selection(&mut f.app, f.buffer);
    assert!(!select(&mut f.app, f.e, at(r[0], 1), at(r[0], 2)));
    assert_eq!(selection(&mut f.app, f.buffer), edited);
    // Built again, they work.
    let r = runs(&mut f.app, f.e);
    assert!(select(&mut f.app, f.e, at(r[0], 1), at(r[0], 2)));
    assert_eq!(selection(&mut f.app, f.buffer), (1, 2));

    // A masked secret: a bullet per grapheme, mapped back to the graphemes' bytes.
    let mut f = field(
        secret("a\u{e9}\u{1F44D}\u{1F3FD}b"),
        InputKind::Secret { revealed: false },
        true,
        wide(200.0),
    );
    let r = runs(&mut f.app, f.e);
    assert!(select(&mut f.app, f.e, at(r[0], 1), at(r[0], 3)));
    assert_eq!(selection(&mut f.app, f.buffer), (1, 11));
    assert!(select(&mut f.app, f.e, at(r[0], 2), at(r[0], 9)));
    assert_eq!(selection(&mut f.app, f.buffer), (3, 12));

    // A line cut into runs of 255 characters: positions in different runs of one line.
    let text = "word ".repeat(120);
    let mut f = field(
        EditBuffer::new(&text),
        InputKind::Text,
        false,
        wide(20_000.0),
    );
    let r = runs(&mut f.app, f.e);
    assert_eq!(r.len(), 3);
    assert!(select(&mut f.app, f.e, at(r[0], 250), at(r[1], 10)));
    assert_eq!(selection(&mut f.app, f.buffer), (250, 265));
    assert!(select(&mut f.app, f.e, at(r[2], 90), at(r[2], 300)));
    assert_eq!(selection(&mut f.app, f.buffer), (600, 600));

    // Another field's run is refused.
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let (a, a_buffer) = text_field(cx, EditBuffer::new("first"));
            let (b, _) = text_field(cx, EditBuffer::new("second"));
            cx.set_children(root, &[a, b]);
            o.set(Some((a, b, a_buffer)));
            root
        }
    });
    let (a, b, a_buffer) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let (ra, rb) = (runs(&mut app, a), runs(&mut app, b));
    assert!(!select(&mut app, a, at(ra[0], 0), at(rb[0], 2)));
    assert!(!select(&mut app, a, at(rb[0], 0), at(rb[0], 2)));
    assert_eq!(selection(&mut app, a_buffer), (5, 5));
    assert!(select(&mut app, a, at(ra[0], 0), at(ra[0], 2)));
    assert_eq!(selection(&mut app, a_buffer), (0, 2));
}

#[test]
fn stale_or_unknown_target_returns_false() {
    let log: Log = Rc::default();
    let out = Rc::new(Cell::new(None));
    let (o, l) = (out.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let list = cx.element();
            let shown = signal(true);
            let rl = l.clone();
            cx.bind_children(list, move |cx| {
                if !shown.get() {
                    return Vec::new();
                }
                let gone = cx.element();
                cx.bind_layout(gone, || sized(40.0, 20.0));
                cx.on_tap(gone, says(&rl, "gone"));
                vec![gone]
            });
            let hide = signal(false);
            let hidden = cx.element();
            cx.bind_layout(hidden, || sized(40.0, 20.0));
            cx.on_tap(hidden, says(&l, "hidden"));
            cx.bind_semantics(hidden, move || Semantics {
                role: Role::Button,
                hidden: hide.get(),
                ..Semantics::default()
            });
            let scroller = cx.element();
            cx.bind_layout(scroller, || sized(100.0, 50.0));
            cx.bind_visual(scroller, || Visual::default().clip(true));
            let offset = signal(0.0_f32);
            cx.bind_transform(scroller, move || Transform::translate(0.0, -offset.get()));
            let row = cx.element();
            cx.bind_layout(row, || sized(100.0, 50.0));
            cx.on_tap(row, says(&l, "row"));
            cx.set_children(scroller, &[row]);
            cx.set_children(root, &[list, hidden, scroller]);
            o.set(Some(((list, shown), (hidden, hide), (row, offset))));
            root
        }
    });
    let ((list, shown), (hidden, hide), (row, offset)) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    tree_of(&mut app);
    let gone = app.children_of(list)[0];
    let gone_id = id_of(&app, gone);
    let mut now = 0;
    let mut frame = |app: &mut App| {
        now += SECOND_NS;
        assert!(app.frame(now).is_some());
    };

    // Removed, with the tree not built since: the screen reader still has its node.
    app.update(|| shown.set(false));
    assert!(!click(&mut app, gone_id));
    frame(&mut app);
    tree_of(&mut app);
    assert!(!click(&mut app, gone_id));
    assert!(!act(&mut app, Action::Focus, gone_id, None));

    // Never handed out, the window, and another tree.
    assert!(!click(&mut app, NodeId(999_999)));
    assert!(!click(&mut app, ROOT));
    let row_id = id_of(&app, row);
    assert!(!app.accessibility_action(ActionRequest {
        action: Action::Click,
        target_tree: TreeId(accesskit::Uuid::from_u128(1)),
        target_node: row_id,
        data: None,
    }));
    // An action nothing carries out.
    assert!(!act(&mut app, Action::Expand, row_id, None));

    // Hidden since the last build; then built hidden and shown again, but not built since:
    // what the screen reader holds is the tree it was given.
    let hidden_id = id_of(&app, hidden);
    app.update(|| hide.set(true));
    assert!(!click(&mut app, hidden_id));
    tree_of(&mut app);
    app.update(|| hide.set(false));
    assert!(!click(&mut app, hidden_id));
    tree_of(&mut app);

    // Scrolled away and repainted, not built since.
    app.update(|| offset.set(60.0));
    frame(&mut app);
    assert!(!click(&mut app, row_id));
    assert!(take(&log).is_empty(), "no handler ran");
    assert!(app.take_requests().is_empty());

    // In the tree again: they work.
    app.update(|| offset.set(0.0));
    frame(&mut app);
    tree_of(&mut app);
    assert!(click(&mut app, row_id));
    assert!(click(&mut app, hidden_id));
    assert_eq!(take(&log), ["row", "hidden"]);
}

#[test]
fn a_scroll_action_that_moves_is_a_press() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let room = signal(true);
            let down = cx.element();
            cx.bind_layout(down, || sized(100.0, 50.0));
            cx.on_scroll_page(down, move |_| room.get_untracked());
            cx.set_children(root, &[down]);
            o.set(Some((down, room, cx.env().press)));
            root
        }
    });
    let (down, room, press) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);
    let id = node_of(&app, &update, down).0;
    assert!(act(&mut app, Action::ScrollDown, id, None));
    assert_eq!(app.update(move || press.get_untracked()), Some(down));
    // One that did not move presses nothing.
    app.update(|| press.set(None));
    app.update(|| room.set(false));
    assert!(!act(&mut app, Action::ScrollDown, id, None));
    assert_eq!(app.update(move || press.get_untracked()), None);
}

#[test]
fn a_later_scroll_position_binding_replaces_the_earlier_one() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let offset = signal(0.0_f32);
            let down = cx.element();
            cx.bind_layout(down, || sized(100.0, 50.0));
            cx.on_scroll_page(down, |_| true);
            cx.bind_scroll_position(down, move || (offset.get(), 300.0));
            cx.bind_scroll_position(down, || (30.0, 300.0));
            cx.set_children(root, &[down]);
            o.set(Some((down, offset)));
            root
        }
    });
    let (down, offset) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let scroll_y = |app: &mut App| {
        let update = tree_of(app);
        node_of(app, &update, down).1.scroll_y()
    };
    assert_eq!(scroll_y(&mut app), Some(30.0));
    // The first binding never runs again: what it read changing changes nothing.
    app.update(|| offset.set(120.0));
    assert_eq!(scroll_y(&mut app), Some(30.0));
}

#[test]
fn scroll_actions_follow_the_room_left() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let offset = signal(0.0_f32);
            let max = signal(300.0_f32);
            let down = cx.element();
            cx.bind_layout(down, || sized(100.0, 50.0));
            cx.on_scroll_page(down, |_| true);
            cx.bind_scroll_position(down, move || (offset.get(), max.get()));
            let across = cx.element();
            cx.bind_layout(across, || sized(100.0, 50.0));
            cx.on_pan(across, Axis::Horizontal, |_| {});
            cx.on_scroll_page(across, |_| true);
            cx.bind_scroll_position(across, || (0.0, 100.0));
            let unknown = cx.element();
            cx.bind_layout(unknown, || sized(100.0, 50.0));
            cx.on_scroll_page(unknown, |_| true);
            cx.set_children(root, &[down, across, unknown]);
            o.set(Some(([down, across, unknown], offset, max)));
            root
        }
    });
    let ([down, across, unknown], offset, max) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.take_accessibility_change());
    let ways = |app: &mut App, e| {
        let update = tree_of(app);
        let n = node_of(app, &update, e).1;
        [
            Action::ScrollUp,
            Action::ScrollDown,
            Action::ScrollLeft,
            Action::ScrollRight,
        ]
        .into_iter()
        .filter(|&a| n.supports_action(a))
        .collect::<Vec<_>>()
    };
    let y = |app: &mut App, e| {
        let update = tree_of(app);
        let n = node_of(app, &update, e).1;
        (n.scroll_y(), n.scroll_y_min(), n.scroll_y_max())
    };

    // At the top: only forward.
    assert_eq!(ways(&mut app, down), [Action::ScrollDown]);
    assert_eq!(y(&mut app, down), (Some(0.0), Some(0.0), Some(300.0)));
    // A move is a change to the tree, with or without a frame.
    app.update(|| offset.set(150.0));
    assert!(app.take_accessibility_change(), "a scroll position");
    assert_eq!(ways(&mut app, down), [Action::ScrollUp, Action::ScrollDown]);
    assert_eq!(y(&mut app, down).0, Some(150.0));
    app.update(|| offset.set(150.0));
    assert!(!app.take_accessibility_change(), "the same position");
    // At the end, give or take float noise: only back.
    app.update(|| offset.set(299.9));
    assert!(app.take_accessibility_change());
    assert_eq!(ways(&mut app, down), [Action::ScrollUp]);
    // Past the end is the end; content that fits has nowhere to go.
    app.update(|| offset.set(400.0));
    assert_eq!(y(&mut app, down).0, Some(300.0));
    app.update(|| max.set(0.0));
    assert!(ways(&mut app, down).is_empty());
    // A position that is no number is none.
    app.update(|| offset.set(f32::NAN));
    assert_eq!(ways(&mut app, down), [Action::ScrollUp, Action::ScrollDown]);
    assert_eq!(y(&mut app, down), (None, None, None));

    // Sideways, along x.
    assert_eq!(ways(&mut app, across), [Action::ScrollRight]);
    let update = tree_of(&mut app);
    let n = node_of(&app, &update, across).1;
    assert_eq!(
        (
            n.scroll_x(),
            n.scroll_x_min(),
            n.scroll_x_max(),
            n.scroll_y()
        ),
        (Some(0.0), Some(0.0), Some(100.0), None)
    );
    // No position: both ways, as a service cannot tell.
    assert_eq!(
        ways(&mut app, unknown),
        [Action::ScrollUp, Action::ScrollDown]
    );
    assert_eq!(y(&mut app, unknown), (None, None, None));
}

#[test]
fn disabled_element_offers_and_takes_no_action() {
    let log: Log = Rc::default();
    let out = Rc::new(Cell::new(None));
    let (o, l) = (out.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let off = || Semantics {
                role: Role::Button,
                disabled: true,
                ..Semantics::default()
            };
            let button = cx.element();
            cx.bind_layout(button, || sized(40.0, 20.0));
            cx.on_tap(button, says(&l, "tap"));
            cx.on_activate(button, says(&l, "activate"));
            cx.bind_semantics(button, off);
            let scroller = cx.element();
            cx.bind_layout(scroller, || sized(100.0, 50.0));
            let sl = l.clone();
            cx.on_scroll_page(scroller, move |_| {
                sl.borrow_mut().push("scroll".into());
                true
            });
            cx.bind_semantics(scroller, off);
            let leaf = cx.text(|| "leaf".into(), style);
            cx.set_children(scroller, &[leaf]);
            let (field, buffer) = text_field(cx, EditBuffer::new("hello"));
            cx.bind_semantics(field, off);
            cx.set_children(root, &[button, scroller, field]);
            o.set(Some((
                [button, scroller, leaf, field],
                buffer,
                cx.env().focus,
            )));
            root
        }
    });
    let ([button, scroller, leaf, field], buffer, focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);
    for e in [button, scroller, field] {
        let n = node_of(&app, &update, e).1;
        assert!(n.is_disabled());
        for a in [
            Action::Click,
            Action::Focus,
            Action::ScrollUp,
            Action::ScrollDown,
            Action::SetTextSelection,
        ] {
            assert!(!n.supports_action(a), "{a:?}");
        }
    }
    let run = runs_of(&update, node_of(&app, &update, field).1)[0].0;
    let data = ActionData::SetTextSelection(TextSelection {
        anchor: at(run, 0),
        focus: at(run, 2),
    });
    let mut requests = vec![
        (Action::Click, button, None),
        (Action::Focus, button, None),
        (Action::ScrollDown, scroller, None),
        (Action::ScrollUp, leaf, None),
        (Action::Click, field, None),
        (Action::Focus, field, None),
    ];
    requests.push((Action::SetTextSelection, field, Some(data)));
    for (action, e, data) in requests {
        let id = id_of(&app, e);
        assert!(!act(&mut app, action, id, data), "{action:?}");
    }
    assert!(take(&log).is_empty());
    assert!(app.take_requests().is_empty());
    assert_eq!(app.update(|| focus.get()), None);
    assert_eq!(selection(&mut app, buffer), (5, 5));
}

#[test]
fn field_with_a_dead_buffer_refuses_focus() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let e = cx.text(String::new, style);
            cx.bind_layout(e, || sized(200.0, 40.0));
            let owner = crate::create_scope(None);
            let buffer = owner.run(|| signal(EditBuffer::new("x")));
            let editable = cx.editable(e, buffer, || false, || false, colors);
            cx.text_input(
                e,
                TextInputConfig::new(editable, buffer, || config(InputKind::Text)),
            );
            cx.set_children(root, &[e]);
            o.set(Some((e, owner, cx.env().focus)));
            root
        }
    });
    let (field, owner, focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    tree_of(&mut app);
    let id = id_of(&app, field);

    app.update(|| owner.dispose());
    assert!(!act(&mut app, Action::Focus, id, None));
    assert!(!click(&mut app, id));
    assert_eq!(app.update(|| focus.get()), None);
    assert!(app.take_requests().is_empty());
    // Built again, it offers neither.
    let update = tree_of(&mut app);
    let n = node_of(&app, &update, field).1;
    assert!(!n.supports_action(Action::Click) && !n.supports_action(Action::Focus));
}

#[test]
fn refusals_change_nothing() {
    let log: Log = Rc::default();
    let out = Rc::new(Cell::new(None));
    let (o, l) = (out.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let fade = signal(1.0_f32);
            let faded = cx.element();
            cx.bind_layout(faded, || sized(40.0, 20.0));
            cx.bind_visual(faded, move || Visual::default().opacity(fade.get()));
            cx.on_tap(faded, says(&l, "faded"));
            // Scrolled so `below` shows; scrolled back, it is just under the clip, painted
            // for its shadow alone.
            let offset = signal(50.0_f32);
            let scroller = cx.element();
            cx.bind_layout(scroller, || sized(100.0, 50.0));
            cx.bind_visual(scroller, || Visual::default().clip(true));
            cx.bind_transform(scroller, move || Transform::translate(0.0, -offset.get()));
            let sl = l.clone();
            cx.on_scroll_page(scroller, move |_| {
                sl.borrow_mut().push("scroll".into());
                true
            });
            cx.accessibility_action(scroller, || "Refresh".into(), says(&l, "refresh"));
            let content = cx.element();
            cx.bind_layout(content, || LayoutStyle {
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            let top = cx.element();
            cx.bind_layout(top, || sized(100.0, 50.0));
            let below = cx.element();
            cx.bind_layout(below, || sized(100.0, 50.0));
            cx.bind_visual(below, || {
                Visual::default().shadow(ShadowStyle {
                    dy: 2.0,
                    blur: 8.0,
                    color: INK,
                })
            });
            cx.on_tap(below, says(&l, "below"));
            cx.set_children(content, &[top, below]);
            cx.set_children(scroller, &[content]);
            let button = cx.element();
            cx.bind_layout(button, || sized(40.0, 20.0));
            cx.on_tap(button, says(&l, "button"));
            let (field, buffer) = text_field(cx, EditBuffer::new("hello"));
            let list = cx.element();
            let shown = signal(true);
            let rl = l.clone();
            cx.bind_children(list, move |cx| {
                if !shown.get() {
                    return Vec::new();
                }
                let row = cx.element();
                cx.bind_layout(row, || sized(40.0, 20.0));
                cx.accessibility_action(row, || "Archive".into(), says(&rl, "archive"));
                vec![row]
            });
            cx.set_children(root, &[faded, scroller, button, field, list]);
            let focus = cx.env().focus;
            o.set(Some((
                [faded, scroller, below, button, field, list],
                (fade, offset, shown),
                buffer,
                focus,
            )));
            root
        }
    });
    let ([faded, scroller, below, button, field, list], (fade, offset, shown), buffer, focus) =
        out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    // Focus somewhere first, so a change to it would show.
    app.update(|| focus.set(Some(button)));
    let update = tree_of(&mut app);
    let id = |e| id_of(&app, e);
    let (faded_id, below_id, button_id) = (id(faded), id(below), id(button));
    let run = runs_of(&update, node_of(&app, &update, field).1)[0].0;
    let refresh = node_of(&app, &update, scroller).1.children()[1];
    let row = app.children_of(list)[0];
    let archive = node_of(&app, &update, row).1.children()[0];
    assert_eq!(app.a11y_key(archive), Some((row, Part::Action(0))));
    app.take_requests();

    // Since the build: faded out, scrolled so `below` is clipped to nothing, the row gone.
    app.update(|| {
        fade.set(0.0);
        offset.set(0.0);
        shown.set(false);
    });
    assert!(app.frame(SECOND_NS).is_some());
    assert_eq!(app.hit_box(below).map(|(.., h)| h), Some(0.0));
    let select = |node| {
        Some(ActionData::SetTextSelection(TextSelection {
            anchor: at(node, 0),
            focus: at(node, 2),
        }))
    };
    let page = Some(ActionData::ScrollUnit(ScrollUnit::Page));
    let cases = [
        ("faded out since the build", Action::Click, faded_id, None),
        ("clipped to nothing since", Action::Click, below_id, None),
        ("a click with data", Action::Click, button_id, page.clone()),
        ("a focus with data", Action::Focus, button_id, page.clone()),
        ("a click on a run", Action::Click, run, None),
        (
            "a selection on a run",
            Action::SetTextSelection,
            run,
            select(run),
        ),
        (
            "a selection on a non-input",
            Action::SetTextSelection,
            button_id,
            select(run),
        ),
        ("a scroll on an action", Action::ScrollDown, refresh, page),
        ("a removed owner's action", Action::Click, archive, None),
    ];
    for (what, action, node, data) in cases {
        assert!(!act(&mut app, action, node, data), "{what}");
        assert!(take(&log).is_empty(), "{what}: no handler ran");
        assert!(app.take_requests().is_empty(), "{what}: nothing queued");
        assert_eq!(app.update(|| focus.get()), Some(button), "{what}: focus");
        assert_eq!(selection(&mut app, buffer), (5, 5), "{what}: selection");
    }
    // The same requests that reach live, fitting targets still work.
    assert!(click(&mut app, refresh));
    let scroller_id = id_of(&app, scroller);
    assert!(act(&mut app, Action::ScrollDown, scroller_id, None));
    assert_eq!(take(&log), ["refresh", "scroll"]);
}

#[test]
fn panicking_action_handlers_are_kept() {
    let calls = Rc::new(Cell::new(0));
    let out = Rc::new(Cell::new(None));
    let (o, c) = (out.clone(), calls.clone());
    // Each handler fails the first time it runs.
    let fails_once = move || {
        let calls = Rc::new(Cell::new(0));
        let c = c.clone();
        move || {
            calls.set(calls.get() + 1);
            c.set(c.get() + 1);
            assert!(calls.get() > 1, "first call fails");
        }
    };
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let activate = cx.element();
            cx.bind_layout(activate, || sized(40.0, 20.0));
            cx.on_activate(activate, fails_once());
            let tap = cx.element();
            cx.bind_layout(tap, || sized(40.0, 20.0));
            cx.on_tap(tap, fails_once());
            let row = cx.element();
            cx.bind_layout(row, || sized(40.0, 20.0));
            cx.accessibility_action(row, || "Archive".into(), fails_once());
            let scroller = cx.element();
            cx.bind_layout(scroller, || sized(40.0, 20.0));
            let once = fails_once();
            cx.on_scroll_page(scroller, move |_| {
                once();
                true
            });
            cx.set_children(root, &[activate, tap, row, scroller]);
            o.set(Some([activate, tap, row, scroller]));
            root
        }
    });
    let [activate, tap, row, scroller] = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);
    let archive = node_of(&app, &update, row).1.children()[0];
    let targets = [
        (Action::Click, id_of(&app, activate)),
        (Action::Click, id_of(&app, tap)),
        (Action::Click, archive),
        (Action::ScrollDown, id_of(&app, scroller)),
    ];
    for (action, id) in targets {
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            act(&mut app, action, id, None)
        }));
        assert!(failed.is_err(), "{action:?}: the panic reaches the caller");
        assert!(
            act(&mut app, action, id, None),
            "{action:?}: the handler was kept"
        );
    }
    assert_eq!(calls.get(), 8);
}

// ---- keyboard focus ----------------------------------------------------------------

mod error;
mod expanded;
mod keys;
mod merge;
mod ring_disabled;
mod roles;
mod scaled;
