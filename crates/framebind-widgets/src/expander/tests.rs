//! The expander: its node and expanded state, the keys and the accessibility actions that open
//! and close it, the body built only while open, and the chevron's turn coming to rest.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, ActionRequest, Role, TreeId};
use framebind_core::testing::{self, AppCounts};
use framebind_core::{
    BuildCx, Density, ElementId, Key, KeyEvent, Modifiers, Rgba, Signal, View, signal,
};
use framebind_render::color::to_linear_premul;
use framebind_test::{Finder, TestApp, heap};

use crate::{
    ColorRole, Look, LookInput, button, column, default_theme, expander, set_look, show_when, text,
};

/// The app: an expander "Details" over a body of a text and a button, and a button after it;
/// the expander's state and the count of the body's builds.
struct Fixture {
    app: TestApp,
    open: Signal<bool>,
    builds: Rc<Cell<u32>>,
}

fn fixture() -> Fixture {
    let builds = Rc::new(Cell::new(0));
    let slot = Rc::new(Cell::new(None));
    let (count, keep) = (builds.clone(), slot.clone());
    let app = TestApp::new(move || {
        let open = signal(false);
        keep.set(Some(open));
        move |cx: &mut BuildCx| -> ElementId {
            let count = count.clone();
            column((
                expander("Details", move || {
                    count.set(count.get() + 1);
                    probe_body()
                })
                .expanded(open),
                button("After").on_tap(|| {}),
            ))
            .build(cx)
        }
    });
    let open = slot.get().expect("built");
    Fixture { app, open, builds }
}

/// Whether the expander is open now.
fn is_open(f: &mut Fixture) -> bool {
    let open = f.open;
    f.app.update(|| open.get_untracked())
}

/// The body both the fixture and the probe below build.
fn probe_body() -> impl View {
    column((text("Inside"), button("Body button").on_tap(|| {})))
}

fn row() -> Finder {
    Finder::label("Details").and_role(Role::Button)
}

fn body() -> Finder {
    Finder::label("Body button").and_role(Role::Button)
}

/// The row's expanded state in the tree now.
fn expanded(app: &mut TestApp) -> Option<bool> {
    let id = app.node(&row()).id;
    let tree = app.tree().clone();
    let (_, node) = tree
        .nodes
        .iter()
        .find(|(i, _)| *i == id)
        .expect("the row is in the tree");
    node.is_expanded()
}

fn key(app: &mut TestApp, key: Key) -> bool {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()))
}

/// Sends `action` to the row's node, as a platform adapter does.
fn act(app: &mut TestApp, action: Action) -> bool {
    let id = app.node(&row()).id;
    app.app_mut().accessibility_action(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: id,
        data: None,
    })
}

#[test]
fn expanded_maps_to_the_accessibility_tree() {
    let mut f = fixture();
    assert_eq!(expanded(&mut f.app), Some(false), "closed at start");
    assert_eq!(
        f.app.nodes(&Finder::label("Details")).len(),
        1,
        "the title is read once"
    );
    f.app.update(|| f.open.set(true));
    f.app.settle();
    assert_eq!(expanded(&mut f.app), Some(true));
}

#[test]
fn an_expand_action_opens_the_expander() {
    let mut f = fixture();
    assert!(act(&mut f.app, Action::Expand));
    f.app.settle();
    assert!(is_open(&mut f));
    assert_eq!(f.app.nodes(&body()).len(), 1, "the body shows");
    assert!(!act(&mut f.app, Action::Expand), "open already");
    assert!(act(&mut f.app, Action::Collapse));
    f.app.settle();
    assert!(!is_open(&mut f));
}

#[test]
fn a_click_toggles_the_expander() {
    let mut f = fixture();
    f.app.tap(&row());
    f.app.settle();
    assert_eq!(expanded(&mut f.app), Some(true));
    f.app.tap(&row());
    f.app.settle();
    assert_eq!(expanded(&mut f.app), Some(false));
}

#[test]
fn enter_toggles_the_expander() {
    let mut f = fixture();
    assert!(key(&mut f.app, Key::Tab), "the row is a Tab stop");
    assert!(key(&mut f.app, Key::Enter));
    f.app.settle();
    assert_eq!(expanded(&mut f.app), Some(true));
    assert!(key(&mut f.app, Key::Char(' ')));
    f.app.settle();
    assert_eq!(expanded(&mut f.app), Some(false), "Space closes it");
}

#[test]
fn right_opens_and_left_closes() {
    let mut f = fixture();
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::Right));
    f.app.settle();
    assert_eq!(expanded(&mut f.app), Some(true));
    assert!(key(&mut f.app, Key::Left));
    f.app.settle();
    assert_eq!(expanded(&mut f.app), Some(false));
    // An arrow toward the state it is in is not the expander's: it goes on, as a focus move.
    key(&mut f.app, Key::Left);
    assert!(!is_open(&mut f));
    let shifted = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    f.app
        .app_mut()
        .key_event(KeyEvent::new(Key::Right, shifted));
    assert!(!is_open(&mut f), "a modifier leaves it closed");
}

/// The counts of what is alive: elements, layout nodes, reactive nodes and waiting
/// announcements. `measure_calls` and `layout_passes` count work done since the app was made, so
/// they only grow.
fn alive(c: AppCounts) -> [usize; 4] {
    [
        c.live_elements,
        c.layout_nodes,
        c.live_reactive_nodes,
        c.pending_announcements,
    ]
}

/// The reactive node the chevron's canvas keeps from its first repaint on, for its life: the
/// tracker of its paint's reads (`framebind_core`'s canvas). It is the row's, made once.
const CHEVRON_TRACKER_NODES: usize = 1;

#[test]
fn a_closed_body_holds_no_elements() {
    let mut f = fixture();
    let closed = f.app.counts();
    assert!(f.app.nodes(&body()).is_empty());
    assert_eq!(f.builds.get(), 0, "never built while closed");
    f.app.update(|| f.open.set(true));
    f.app.settle();
    assert_eq!(f.app.nodes(&body()).len(), 1);
    let open = f.app.counts();
    assert!(open.live_elements > closed.live_elements);
    assert!(open.live_reactive_nodes > closed.live_reactive_nodes);
    f.app.update(|| f.open.set(false));
    f.app.settle();
    assert!(f.app.nodes(&body()).is_empty());
    let after = f.app.counts();
    assert_eq!(
        after.live_elements, closed.live_elements,
        "elements disposed"
    );
    assert_eq!(
        after.live_reactive_nodes,
        closed.live_reactive_nodes + CHEVRON_TRACKER_NODES,
        "the body's signals, bindings and handlers are disposed"
    );
}

/// The heap operations of the first open of an app of `part` (built over the state) and a
/// button, from the write to the settled frame, and the elements it adds.
fn first_open(part: fn(&mut BuildCx, Signal<bool>) -> ElementId) -> (u64, usize) {
    let slot = Rc::new(Cell::new(None));
    let keep = slot.clone();
    let mut probe = TestApp::new(move || {
        let open = signal(false);
        keep.set(Some(open));
        move |cx: &mut BuildCx| -> ElementId {
            let part = part(cx, open);
            let after = button("After").on_tap(|| {}).build(cx);
            let root = cx.element();
            cx.set_children(root, &[part, after]);
            root
        }
    });
    let open = slot.get().expect("built");
    let closed = probe.counts().live_elements;
    let ops = heap::count(|| {
        probe.update(|| open.set(true));
        probe.settle();
    })
    .1;
    (ops, probe.counts().live_elements - closed)
}

/// The body alone in a [`show_when`] over the state, with no expander.
fn body_part(cx: &mut BuildCx, open: Signal<bool>) -> ElementId {
    show_when(move || open.get(), probe_body).build(cx)
}

/// The expander's row alone: its chevron turns and its node says the state.
fn row_part(cx: &mut BuildCx, open: Signal<bool>) -> ElementId {
    let source = crate::look::theme_source(cx);
    let title: Rc<dyn Fn() -> String> = Rc::new(|| "Details".to_owned());
    super::build_row(cx, source, open, &title)
}

/// What an open may cost beyond its body's build and its row's change, each measured alone: 3
/// operations on the first open (2026-12-20: 268 against 235 and 30).
const OPEN_MARGIN_OPS: u64 = 8;

#[test]
fn toggling_allocates_only_the_body() {
    let mut f = fixture();
    let row_id = f.app.node(&row()).id;
    let closed = f.app.counts();
    let ((body_ops, body_elements), (row_ops, _)) = (first_open(body_part), first_open(row_part));
    let ops = heap::count(|| {
        f.app.update(|| f.open.set(true));
        f.app.settle();
    })
    .1;
    assert!(
        ops <= body_ops + row_ops + OPEN_MARGIN_OPS,
        "an open costs its body and its row: {ops} against {body_ops} and {row_ops}"
    );
    assert_eq!(
        f.app.counts().live_elements - closed.live_elements,
        body_elements,
        "an open adds the body's elements only"
    );
    assert_eq!(f.builds.get(), 1, "the body is built once");
    assert_eq!(f.app.node(&row()).id, row_id, "the row is kept");
    f.app.update(|| f.open.set(false));
    f.app.settle();
    let mut want = alive(closed);
    want[2] += CHEVRON_TRACKER_NODES;
    assert_eq!(
        alive(f.app.counts()),
        want,
        "a close leaves the closed counts"
    );
    // Once open, a close and an open cost the same every time: nothing is kept between them.
    let cycle = |f: &mut Fixture| {
        heap::count(|| {
            f.app.update(|| f.open.set(true));
            f.app.settle();
            f.app.update(|| f.open.set(false));
            f.app.settle();
        })
        .1
    };
    cycle(&mut f);
    let (second, third) = (cycle(&mut f), cycle(&mut f));
    assert_eq!(second, third, "a toggle cycle keeps nothing");
    assert_eq!(alive(f.app.counts()), want, "and ends where it began");
    assert_eq!(f.builds.get(), 4);
    f.app.assert_steady();
}

#[test]
fn a_second_expand_before_a_frame_is_refused() {
    let mut f = fixture();
    assert!(act(&mut f.app, Action::Expand));
    assert!(
        !act(&mut f.app, Action::Expand),
        "the first opened it: no frame needed"
    );
    f.app.settle();
    assert!(is_open(&mut f), "the second did not close it");
    assert_eq!(f.builds.get(), 1, "built once");
    assert_eq!(expanded(&mut f.app), Some(true));
}

/// A colour no other role of the default look has.
const HOVER: Rgba = Rgba(10, 200, 30, 255);

fn hover_look(input: LookInput) -> crate::Theme {
    let base = default_theme(input.dark);
    let colors = base.colors.with_role(ColorRole::Hover, HOVER);
    crate::Theme::new(colors, base.type_scale, base.space, base.radius)
        .with_controls(base.controls)
        .with_materials(base.materials)
        .with_levels(base.levels)
}

/// The quads of the last frame filled with `color`.
fn filled(app: &TestApp, color: Rgba) -> usize {
    let want = to_linear_premul(color);
    testing::instances(app.scene())
        .quads
        .iter()
        .filter(|q| (0..4).all(|i| (q.fill[i] - want[i]).abs() < 1e-4))
        .count()
}

#[test]
fn a_hovered_row_shows_the_hover_fill() {
    let mut f = fixture();
    f.app.update(|| set_look(Look::new(hover_look)));
    f.app.settle();
    assert_eq!(filled(&f.app, HOVER), 0, "at rest");
    let (x, y) = f.app.node(&row()).middle_dp();
    let counts = f.app.counts();
    f.app.hover(x, y);
    f.app.settle();
    assert_eq!(filled(&f.app, HOVER), 1, "the row under the pointer");
    assert!(!is_open(&mut f), "a hover opens nothing");
    let after = f.app.counts();
    assert_eq!(after.layout_passes, counts.layout_passes, "no layout");
    f.app.hover_end();
    f.app.settle();
    assert_eq!(filled(&f.app, HOVER), 0, "gone when the pointer leaves");
    f.app.assert_at_rest();
}

#[test]
fn the_chevron_turn_ends_at_rest() {
    let mut f = fixture();
    f.app.assert_at_rest();
    f.app.update(|| f.open.set(true));
    let mut frames = 0;
    while f.app.frame() {
        frames += 1;
        assert!(frames < 60, "the turn never ends");
    }
    assert!(frames > 2, "the chevron turns over frames: {frames}");
    f.app.assert_at_rest();
    f.app.app_mut().set_reduce_motion(true);
    f.app.settle();
    f.app.update(|| f.open.set(false));
    let mut reduced = 0;
    while f.app.frame() {
        reduced += 1;
        assert!(reduced < 60, "the turn never ends");
    }
    assert!(
        reduced <= 2,
        "with reduce motion it turns at once: {reduced}"
    );
    f.app.assert_at_rest();
}

#[test]
fn the_row_meets_each_density_floor() {
    let mut f = fixture();
    for (density, floor) in [(Density::Touch, 44.0), (Density::Compact, 24.0)] {
        f.app.app_mut().set_density(density);
        f.app.settle();
        let height = f.app.node(&row()).bounds_dp.height();
        assert!(height >= floor, "{density:?}: {height} dp");
    }
}
