use framebind_core::testing;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Action, ActionRequest, Node, NodeId, Role, Toggled, TreeId, TreeUpdate};
use accesskit_consumer::{NodeRef, common_filter};
use framebind_core::{
    App, BuildCx, Dimension, LayoutStyle, PointerEvent, PointerPhase, Signal, View, signal,
};

use framebind_render::color::to_linear_premul;

use super::painter;
use crate::{
    Navigator, SwipeEdge, TypeRole, button, column, default_theme, divider, navigator, scroll_view,
    spacer, swipe_row, text, virtual_list,
};

const MS: i64 = 1_000_000;

/// The app's tree, checked the way a platform adapter takes it: building a consumer tree
/// from it panics when it is malformed.
pub(crate) fn tree(app: &mut App) -> TreeUpdate {
    let update = app.accessibility_tree();
    drop(accesskit_consumer::Tree::new(update.clone(), false));
    update
}

/// Every node of `role`, in tree order.
pub(super) fn all(u: &TreeUpdate, role: Role) -> Vec<(NodeId, &Node)> {
    u.nodes
        .iter()
        .filter(|(_, n)| n.role() == role)
        .map(|(id, n)| (*id, n))
        .collect()
}

/// The one node of `role`.
pub(crate) fn only(u: &TreeUpdate, role: Role) -> (NodeId, &Node) {
    let found = all(u, role);
    assert_eq!(found.len(), 1, "one {role:?} in {:?}", summary(u));
    found[0]
}

/// The one node of `role` labelled `label`.
pub(super) fn labelled<'u>(u: &'u TreeUpdate, role: Role, label: &str) -> (NodeId, &'u Node) {
    let found: Vec<_> = all(u, role)
        .into_iter()
        .filter(|(_, n)| n.label() == Some(label))
        .collect();
    assert_eq!(found.len(), 1, "one {role:?} {label:?} in {:?}", summary(u));
    found[0]
}

/// Every label and value in the tree: what a service may read out.
pub(crate) fn words(u: &TreeUpdate) -> Vec<&str> {
    u.nodes
        .iter()
        .flat_map(|(_, n)| n.label().into_iter().chain(n.value()))
        .collect()
}

/// Each node's role, label and value, for failure messages.
pub(super) fn summary(u: &TreeUpdate) -> Vec<(Role, Option<&str>, Option<&str>)> {
    u.nodes
        .iter()
        .map(|(_, n)| (n.role(), n.label(), n.value()))
        .collect()
}

/// Runs `action` on `id`, as a service does.
pub(crate) fn act(app: &mut App, id: NodeId, action: Action) -> bool {
    app.accessibility_action(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: id,
        data: None,
    })
}

/// Node `id`'s name and placeholder as a platform adapter reads them: AccessKit exposes a
/// text input's placeholder only while the input is empty.
pub(super) fn name_and_placeholder(u: &TreeUpdate, id: NodeId) -> (Option<String>, Option<String>) {
    let tree = accesskit_consumer::Tree::new(u.clone(), false);
    let state = tree.state();
    let n = state
        .node_by_tree_local_id(id, TreeId::ROOT)
        .expect("in the tree");
    (n.label(), n.placeholder().map(str::to_owned))
}

/// The role and label of every node a platform adapter shows: the ones AccessKit's
/// filter keeps (generic containers flattened, hidden subtrees and children clipped away
/// by a clipping ancestor left out), walked from the root.
pub(super) fn shown(u: &TreeUpdate) -> Vec<(Role, Option<String>)> {
    fn walk(n: &NodeRef, out: &mut Vec<(Role, Option<String>)>) {
        for child in n.filtered_children(&common_filter) {
            out.push((child.role(), child.label()));
            walk(&child, out);
        }
    }
    let tree = accesskit_consumer::Tree::new(u.clone(), false);
    let mut out = Vec::new();
    walk(&tree.state().root(), &mut out);
    out
}

/// An app 400 × 800 dp at scale 1 over `root`, painted once.
fn app<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> App {
    let mut app = App::new(painter(), root);
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    app
}

/// A box `h` dp tall.
fn block(h: f32) -> impl View {
    move |cx: &mut BuildCx| {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(h),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        e
    }
}

/// A row of buttons wider than its window wraps onto more lines. A service
/// finds every button in reading order, and each one's box is where it is drawn and where
/// a touch reaches it.
#[test]
fn wrapping_button_row_keeps_every_button_reachable() {
    let names = ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot"];
    let taps = Rc::new(RefCell::new(Vec::new()));
    let t = taps.clone();
    let mut app = App::new(painter(), move || {
        let buttons: Vec<_> = (0..names.len())
            .map(|i| {
                let t = t.clone();
                button(move || names[i].to_string()).on_tap(move || t.borrow_mut().push(i))
            })
            .collect();
        column((crate::row(buttons).wrap().gap(8.0),))
    });
    // 250 dp: Soft's 15 dp medium labels are wider than the old 14 dp regular ones, and 240 dp
    // holds two of these buttons a line.
    app.set_viewport(250, 800, 1.0);
    let frame = app.frame(0).expect("first frame");
    let u = tree(&mut app);

    let read: Vec<Option<String>> = shown(&u)
        .into_iter()
        .filter(|(role, _)| *role == Role::Button)
        .map(|(_, label)| label)
        .collect();
    assert_eq!(read, names.map(|n| Some(n.to_owned())), "in reading order");

    let boxes: Vec<[f32; 4]> = names
        .iter()
        .map(|n| {
            let b = labelled(&u, Role::Button, n).1.bounds().expect("bounds");
            let (x, y) = (b.x0 as f32, b.y0 as f32);
            [x, y, b.x1 as f32 - x, b.y1 as f32 - y]
        })
        .collect();
    let mut lines: Vec<u32> = boxes.iter().map(|b| b[1].to_bits()).collect();
    lines.dedup();
    assert_eq!(lines.len(), 2, "three to a line: {boxes:?}");
    for b in &boxes {
        assert!(
            b[0] >= 0.0 && b[0] + b[2] <= 250.0,
            "inside the window: {b:?}"
        );
        // Drawn at the look's control height; the hit outset reaches the 48 dp target.
        assert!(b[3] >= 44.0, "a full control height: {b:?}");
    }
    // Filled buttons: drawn where their boxes are.
    let primary = to_linear_premul(default_theme(false).colors.primary_fill);
    let drawn: Vec<[f32; 4]> = testing::instances(&frame.scene)
        .quads
        .iter()
        .filter(|q| q.fill == primary)
        .map(|q| q.bounds)
        .collect();
    // The tree's boxes go through `f64` (as corners), so they may differ in the last bit.
    let near = |a: &[f32; 4], b: &[f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
    assert!(
        drawn.len() == boxes.len() && drawn.iter().zip(&boxes).all(|(d, b)| near(d, b)),
        "drawn at {drawn:?}, in the tree at {boxes:?}"
    );
    // And each one works by touch at the middle of its box.
    for (i, b) in boxes.iter().enumerate() {
        let (x, y) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
        let at = (i as i64 + 1) * 500 * MS;
        app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, at));
        app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, at + 30 * MS));
    }
    assert_eq!(*taps.borrow(), (0..names.len()).collect::<Vec<_>>());
}

#[test]
fn button_is_labelled_once_and_clickable() {
    let taps = Rc::new(Cell::new(0));
    let t = taps.clone();
    let mut app =
        app(move || column((button(|| "Save".to_string()).on_tap(move || t.set(t.get() + 1)),)));
    let u = tree(&mut app);
    let (save, node) = labelled(&u, Role::Button, "Save");
    assert!(!node.is_disabled());
    assert!(node.supports_action(Action::Click));
    assert_eq!(words(&u), ["Save"], "read once, as the button's label");
    assert!(act(&mut app, save, Action::Click));
    assert_eq!(taps.get(), 1);
}

#[test]
fn button_label_change_is_read_once() {
    let out: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let o = out.clone();
    let mut app = app(move || {
        let n = signal(0_u32);
        o.set(Some(n));
        column((button(move || format!("Saved {}", n.get())).on_tap(|| {}),))
    });
    let n = out.get().expect("built");
    assert_eq!(words(&tree(&mut app)), ["Saved 0"]);
    // The label's text changes with it, and stays hidden behind the button's name.
    app.update(|| n.set(1));
    app.frame(1_000_000_000).expect("the label repaints");
    let u = tree(&mut app);
    assert_eq!(words(&u), ["Saved 1"], "{:?}", summary(&u));
}

#[test]
fn button_without_tap_is_disabled_and_reports_selected() {
    let out: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let o = out.clone();
    let mut app = app(move || {
        let dark = signal(false);
        o.set(Some(dark));
        column((
            button(|| "Off".to_string()),
            button(|| "Dark".to_string())
                .on_tap(|| {})
                .selected(move || dark.get()),
            button(|| "Plain".to_string()).on_tap(|| {}),
        ))
    });
    let dark = out.get().expect("built");
    let u = tree(&mut app);
    let (off, node) = labelled(&u, Role::Button, "Off");
    assert!(node.is_disabled());
    assert!(!node.supports_action(Action::Click));
    assert_eq!(
        labelled(&u, Role::Button, "Dark").1.is_selected(),
        Some(false)
    );
    assert_eq!(labelled(&u, Role::Button, "Plain").1.is_selected(), None);
    assert!(
        !act(&mut app, off, Action::Click),
        "a disabled button does nothing"
    );

    app.update(move || dark.set(true));
    let u = tree(&mut app);
    assert_eq!(
        labelled(&u, Role::Button, "Dark").1.is_selected(),
        Some(true)
    );
}

#[test]
fn titles_are_headings_and_spacers_are_hidden() {
    let mut app = app(|| {
        column((
            text(|| "Settings".to_string()).style(TypeRole::Title),
            text(|| "Theme".to_string()).style(TypeRole::Headline),
            text(|| "Pick one".to_string()),
            text(|| "Note".to_string()).style(TypeRole::Caption),
            spacer(),
            divider(),
        ))
    });
    let u = tree(&mut app);
    labelled(&u, Role::Heading, "Settings");
    labelled(&u, Role::Heading, "Theme");
    let labels: Vec<_> = all(&u, Role::Label)
        .into_iter()
        .map(|(_, n)| n.value())
        .collect();
    assert_eq!(labels, [Some("Pick one"), Some("Note")]);
    // The window, the column and the four texts: no spacer or divider.
    assert_eq!(u.nodes.len(), 6, "{:?}", summary(&u));
}

#[test]
fn virtual_list_reports_full_count() {
    let out: Rc<Cell<Option<Signal<usize>>>> = Rc::default();
    let o = out.clone();
    let mut app = app(move || {
        let len = signal(10_000_usize);
        o.set(Some(len));
        column((virtual_list(
            move || len.get(),
            100.0,
            |i| text(move || format!("row {i}")),
        ),))
    });
    let len = out.get().expect("built");
    let u = tree(&mut app);
    let (list, node) = only(&u, Role::List);
    assert_eq!(node.size_of_set(), Some(10_000));
    assert!(node.supports_action(Action::ScrollDown));
    assert!(!node.supports_action(Action::ScrollUp), "at the top");
    // Each item's position, checked against its row's text where that shows (a row
    // scrolled partly out may have its text clipped away).
    let rows = |u: &TreeUpdate| -> Vec<usize> {
        all(u, Role::ListItem)
            .into_iter()
            .map(|(_, item)| {
                let i = item.position_in_set().expect("a position");
                for c in item.children() {
                    let (_, n) = u.nodes.iter().find(|(id, _)| id == c).expect("a child");
                    assert_eq!(n.value(), Some(format!("row {i}").as_str()));
                }
                i
            })
            .collect()
    };
    let expected = |r: std::ops::RangeInclusive<usize>| -> Vec<usize> { r.collect() };
    // The 8 rows that show; the 4 built below them are culled, so not in the tree.
    assert_eq!(rows(&u), expected(0..=7));
    assert!(u.nodes.len() < 40, "{} nodes", u.nodes.len());

    // A page forward (800 − 48 dp) builds the rows it brings in.
    assert!(act(&mut app, list, Action::ScrollDown));
    app.frame(16 * MS).expect("a frame");
    let u = tree(&mut app);
    assert_eq!(only(&u, Role::List).1.scroll_y(), Some(752.0));
    assert_eq!(rows(&u), expected(7..=15));
    assert_eq!(only(&u, Role::List).1.size_of_set(), Some(10_000));

    // The count follows `len`: down to 3, the offset clamps and the rows go.
    app.update(move || len.set(3));
    app.frame(32 * MS).expect("a frame");
    let u = tree(&mut app);
    assert_eq!(only(&u, Role::List).1.size_of_set(), Some(3));
    assert_eq!(rows(&u), expected(0..=2));
}

/// A scroll view 800 dp tall over `content` dp of content, with its offset.
fn scroller(content: f32) -> (App, Signal<f32>) {
    let out: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let o = out.clone();
    let app = app(move || {
        let offset = signal(0.0_f32);
        o.set(Some(offset));
        column((scroll_view((block(content),)).offset(offset),))
    });
    (app, out.get().expect("built"))
}

fn offset(app: &mut App, s: Signal<f32>) -> f32 {
    app.update(move || s.get_untracked())
}

#[test]
fn scroll_page_moves_and_stops_at_end() {
    // 2000 dp of content in 800 dp: the range is 0..=1200.
    let (mut app, o) = scroller(2_000.0);
    let mut now = 0;
    let mut frame = |app: &mut App| {
        now += 16;
        app.frame(now * MS);
    };
    let ways = |u: &TreeUpdate| {
        let (id, n) = only(u, Role::ScrollView);
        (
            id,
            n.scroll_y(),
            n.supports_action(Action::ScrollUp),
            n.supports_action(Action::ScrollDown),
        )
    };

    let u = tree(&mut app);
    let (view, y, back, forward) = ways(&u);
    assert_eq!((y, back, forward), (Some(0.0), false, true), "at the top");

    assert!(act(&mut app, view, Action::ScrollDown));
    assert_eq!(offset(&mut app, o), 752.0, "a viewport less 48 dp");
    frame(&mut app);
    let (_, y, back, forward) = ways(&tree(&mut app));
    assert_eq!(
        (y, back, forward),
        (Some(752.0), true, true),
        "in the middle"
    );

    assert!(act(&mut app, view, Action::ScrollDown));
    assert_eq!(offset(&mut app, o), 1_200.0, "clamped to the end");
    frame(&mut app);
    let (_, y, back, forward) = ways(&tree(&mut app));
    assert_eq!(
        (y, back, forward),
        (Some(1_200.0), true, false),
        "at the end"
    );

    assert!(!act(&mut app, view, Action::ScrollDown), "no room left");
    assert_eq!(offset(&mut app, o), 1_200.0);

    assert!(act(&mut app, view, Action::ScrollUp));
    assert_eq!(offset(&mut app, o), 448.0);
    assert!(act(&mut app, view, Action::ScrollUp));
    assert_eq!(offset(&mut app, o), 0.0);
    assert!(!act(&mut app, view, Action::ScrollUp));
}

#[test]
fn horizontal_scroll_pages_sideways() {
    let out: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let o = out.clone();
    let mut app = app(move || {
        let offset = signal(0.0_f32);
        o.set(Some(offset));
        let wide = |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || LayoutStyle {
                width: Dimension::Dp(2_000.0),
                height: Dimension::Dp(100.0),
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            e
        };
        column((scroll_view((wide,))
            .horizontal()
            .offset(offset)
            .extent(100.0),))
    });
    let o = out.get().expect("built");
    let u = tree(&mut app);
    let (view, node) = only(&u, Role::ScrollView);
    assert_eq!(node.scroll_x(), Some(0.0));
    assert_eq!(node.scroll_y(), None);
    assert!(node.supports_action(Action::ScrollRight));
    assert!(!node.supports_action(Action::ScrollLeft));
    assert!(!node.supports_action(Action::ScrollDown));
    // A 400 dp wide viewport: a page is 352 dp.
    assert!(act(&mut app, view, Action::ScrollRight));
    assert_eq!(offset(&mut app, o), 352.0);
    assert!(act(&mut app, view, Action::ScrollLeft));
    assert_eq!(offset(&mut app, o), 0.0);
}

#[test]
fn scroll_page_stops_a_fling() {
    let (mut app, o) = scroller(50_000.0);
    // A quick flick up: 300 dp in 48 ms.
    let mut t = 0;
    let touch = |phase, y: f32, t: i64| PointerEvent::touch(phase, 0, 200.0, y, t * MS);
    app.pointer(touch(PointerPhase::Down, 600.0, t));
    for y in [500.0, 400.0, 300.0] {
        t += 16;
        app.pointer(touch(PointerPhase::Move, y, t));
        app.frame(t * MS);
    }
    app.pointer(touch(PointerPhase::Up, 300.0, t));
    for _ in 0..3 {
        t += 16;
        app.frame(t * MS);
    }
    let flinging = offset(&mut app, o);
    t += 16;
    app.frame(t * MS);
    assert!(offset(&mut app, o) > flinging, "it flings");

    let view = only(&tree(&mut app), Role::ScrollView).0;
    let before = offset(&mut app, o);
    assert!(act(&mut app, view, Action::ScrollDown));
    let paged = offset(&mut app, o);
    assert_eq!(paged, before + 752.0);
    for _ in 0..30 {
        t += 16;
        app.frame(t * MS);
    }
    assert_eq!(offset(&mut app, o), paged, "the fling stopped");
}

#[test]
fn swipe_row_has_an_action_button() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let (a, b) = (log.clone(), log.clone());
    let mut app = app(move || {
        column((
            swipe_row(text(|| "Mail".to_string()))
                .on_swipe(SwipeEdge::End, move || a.borrow_mut().push("end"))
                .on_swipe(SwipeEdge::Start, move || b.borrow_mut().push("start"))
                .button_label(SwipeEdge::Start, || "Archive".to_string()),
            // No handler, no action.
            swipe_row(text(|| "Plain".to_string())),
        ))
    });
    let u = tree(&mut app);
    assert_eq!(all(&u, Role::Button).len(), 2, "{:?}", summary(&u));
    let archive = labelled(&u, Role::Button, "Archive").0;
    let end = labelled(&u, Role::Button, "Swipe end").0;
    assert!(act(&mut app, end, Action::Click));
    assert_eq!(*log.borrow(), ["end"]);
    assert!(act(&mut app, archive, Action::Click));
    assert_eq!(*log.borrow(), ["end", "start"]);
}

#[test]
fn covered_screen_is_absent() {
    let slot: Rc<Cell<Option<Navigator>>> = Rc::default();
    let s = slot.clone();
    let mut app = app(move || {
        let (nav, view) = navigator(|_| text(|| "Home".to_string()));
        s.set(Some(nav));
        view
    });
    let nav = slot.get().expect("built");
    let now = Cell::new(0);
    let frame = |app: &mut App| {
        now.set(now.get() + 16);
        app.repaint_all();
        app.frame(now.get() * MS).expect("invalidated").wants_next
    };
    let settle = |app: &mut App| {
        for _ in 0..600 {
            if !frame(app) {
                return;
            }
        }
        panic!("never settled");
    };
    settle(&mut app);
    let u = tree(&mut app);
    assert_eq!(words(&u), ["Home"]);
    // The top screen is a group: no node a service reads, only its content.
    assert_eq!(
        all(&u, Role::GenericContainer).len() + 2,
        u.nodes.len(),
        "the window, the text and groups: {:?}",
        summary(&u)
    );

    app.update(move || nav.push(|| text(|| "Detail".to_string())));
    // While it slides in, the screen below is covered already.
    for _ in 0..3 {
        frame(&mut app);
    }
    let u = tree(&mut app);
    assert_eq!(words(&u), ["Detail"]);
    settle(&mut app);
    let u = tree(&mut app);
    assert_eq!(words(&u), ["Detail"]);

    assert!(app.update(move || nav.pop()));
    // The screen sliding out is gone from the tree at once; the one below shows once it
    // is painted again.
    assert_eq!(words(&tree(&mut app)), [""; 0]);
    frame(&mut app);
    assert_eq!(words(&tree(&mut app)), ["Home"]);
    settle(&mut app);
    assert_eq!(words(&tree(&mut app)), ["Home"]);
}

#[test]
fn toggled_is_unset_on_plain_buttons() {
    let mut app = app(|| column((button(|| "Go".to_string()).on_tap(|| {}),)));
    let u = tree(&mut app);
    assert_eq!(
        labelled(&u, Role::Button, "Go").1.toggled(),
        None::<Toggled>
    );
}
