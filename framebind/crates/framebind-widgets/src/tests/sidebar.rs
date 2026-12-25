//! The drawn sidebar: its tree, taps and keys, the pane that hides and shows and that lies over the
//! content of a narrow window, the tokens each look gives it, the rule that says whether a window has
//! room for it, and what its changes cost.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{NodeId, Role};
use framebind_core::testing;
use framebind_core::{
    BackEvent, BuildCx, Density, ElementId, GlassModel, GlassStyle, Key, KeyEvent, Memo, Modifiers,
    PointerEvent, PointerPhase, Rgba, ShadowStyle, Signal, View, signal,
};
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::hover::draw_to_rest;
use super::{boxes, close_to, contrast, premul, quads};
use crate::theme::faded;
use crate::{
    ButtonVariant, ColorRole, GlassTokens, Level, Levels, Look, LookInput,
    MIN_WIDTH_WITH_SIDEBAR_DP, Material, MaterialRole, SOFT, SidebarPane, SidebarStyle, Theme,
    TypeRole, button, column, default_theme, dialog, icons, set_look, sidebar, sidebar_button,
    sidebar_fits, text,
};

const NAMES: [&str; 4] = ["Home", "List", "Text", "Lab"];
const WIDTH: f64 = 900.0;
const HEIGHT: f64 = 600.0;

type Opened = Rc<RefCell<Vec<usize>>>;
/// The signals the root makes, once it is built.
type Signals = Rc<Cell<Option<(Signal<usize>, Signal<bool>, SidebarPane)>>>;

/// A window that holds the sidebar of four rows and a page with a button, and what drives it.
struct Fixture {
    app: TestApp,
    selected: Signal<usize>,
    /// What the person wants, as the app keeps it.
    wanted: Signal<bool>,
    pane: SidebarPane,
    opened: Opened,
    builds: Rc<Cell<u32>>,
}

fn window(height_px: u32) -> TestAppConfig {
    TestAppConfig {
        width_px: WIDTH as u32,
        height_px,
        scale: 1.0,
        ..TestAppConfig::default()
    }
}

/// The page beside the pane: a toggle of the pane, and a button with no fill of its own.
fn page(pane: SidebarPane) -> impl View + 'static {
    column((
        sidebar_button("Sidebar", pane),
        button("Inside").variant(ButtonVariant::Plain).on_tap(|| {}),
    ))
}

/// The sidebar of the fixture's rows in `look` at `density`, in a window `height_px` tall.
fn fixture_with(look: Look, density: Density, height_px: u32) -> Fixture {
    let (opened, builds) = (Opened::default(), Rc::new(Cell::new(0)));
    let slot = Signals::default();
    let (log, count, keep) = (opened.clone(), builds.clone(), slot.clone());
    let mut app = TestApp::from_config(window(height_px), move || {
        move |cx: &mut BuildCx| -> ElementId {
            set_look(look);
            let (selected, wanted) = (signal(0_usize), signal(true));
            let pane = SidebarPane::new(cx, wanted);
            keep.set(Some((selected, wanted, pane)));
            count.set(count.get() + 1);
            let mut view = sidebar("Gallery", selected, pane, "Sidebar", page(pane))
                .on_open(move |index| log.borrow_mut().push(index));
            for name in NAMES {
                view = view.row(name, |r| r);
            }
            // In a box of its own, as an app's root has: a root's fill clears the window and is no
            // quad the tests can read.
            column((view,)).build(cx)
        }
    });
    app.app_mut().set_density(density);
    app.settle();
    let (selected, wanted, pane) = slot.get().expect("built");
    Fixture {
        app,
        selected,
        wanted,
        pane,
        opened,
        builds,
    }
}

/// The fixture with a pane the app can hide, at `Compact`.
fn fixture_in(look: Look) -> Fixture {
    fixture_with(look, Density::Compact, HEIGHT as u32)
}

fn fixture() -> Fixture {
    fixture_in(SOFT)
}

fn input(dark: bool, density: Density) -> LookInput {
    LookInput::new(dark, density, false, false, false)
}

fn soft(dark: bool) -> Theme {
    SOFT.theme(input(dark, Density::Compact))
}

fn row(name: &str) -> Finder {
    Finder::label(name).and_role(Role::ListItem)
}

/// The pane: the list beside the content, and the modal group over it, which has the name then.
fn pane() -> Finder {
    Finder::label("Gallery")
}

/// A handle of its own for a sidebar that shows its pane.
fn own_pane(cx: &mut BuildCx) -> SidebarPane {
    SidebarPane::new(cx, signal(true))
}

fn toggle() -> Finder {
    Finder::label("Sidebar").and_role(Role::Button)
}

/// Taps `find` and draws what the tap changed.
fn tap(app: &mut TestApp, find: &Finder) {
    app.tap(find);
    app.settle();
}

fn press(app: &mut TestApp, key: Key) -> bool {
    press_with(app, key, Modifiers::default())
}

fn press_with(app: &mut TestApp, key: Key, modifiers: Modifiers) -> bool {
    app.app_mut().key_event(KeyEvent::new(key, modifiers))
}

const SHIFT: Modifiers = Modifiers {
    shift: true,
    ctrl: false,
    alt: false,
    meta: false,
};

/// The modifiers of the key that hides and shows the pane.
const HIDE_KEYS: Modifiers = Modifiers {
    shift: false,
    ctrl: true,
    alt: false,
    meta: true,
};

fn hide_by_key(app: &mut TestApp) -> bool {
    press_with(app, Key::Char('s'), HIDE_KEYS)
}

fn focused(app: &mut TestApp) -> NodeId {
    app.app_mut().accessibility_tree().focus
}

fn bounds(app: &mut TestApp, find: &Finder) -> [f64; 4] {
    let b = app.node(find).bounds_dp;
    [b.x0, b.y0, b.x1, b.y1]
}

/// The quads filled with exactly `color`.
fn filled(app: &TestApp, color: Rgba) -> Vec<QuadInstance> {
    let want = premul(color);
    quads(app)
        .into_iter()
        .filter(|q| (0..4).all(|i| close_to(q.fill[i], want[i], 1e-4)))
        .collect()
}

/// The colours of the glyphs drawn inside `find`'s box.
fn glyphs_in(app: &mut TestApp, find: &Finder) -> Vec<[f32; 4]> {
    let [x0, y0, x1, y1] = bounds(app, find).map(|v| v as f32);
    testing::instances(app.scene())
        .glyphs
        .iter()
        .filter(|g| {
            g.bounds[0] >= x0 && g.bounds[0] < x1 && g.bounds[1] >= y0 - 2.0 && g.bounds[1] < y1
        })
        .map(|g| g.color)
        .collect()
}

fn selected_row(app: &mut TestApp) -> Vec<String> {
    let tree = app.tree().clone();
    tree.nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ListItem && n.is_selected() == Some(true))
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .collect()
}

// ---- the tree, taps and keys ----

#[test]
fn sidebar_is_a_list_with_one_selected_item() {
    let mut f = fixture();
    let list = f.app.node(&pane());
    assert_eq!(f.app.nodes(&Finder::role(Role::ListItem)).len(), 4);
    let tree = f.app.tree().clone();
    let node = |id: NodeId| &tree.nodes.iter().find(|(i, _)| *i == id).expect("a node").1;
    // Every row is under the list, and each says whether it is the selected one.
    let mut below = vec![list.id];
    let mut rows = Vec::new();
    while let Some(id) = below.pop() {
        let n = node(id);
        if n.role() == Role::ListItem {
            rows.push((n.label().map(str::to_owned), n.is_selected()));
        }
        below.extend(n.children().iter().rev());
    }
    let want: Vec<_> = NAMES
        .iter()
        .map(|n| (Some((*n).to_owned()), Some(*n == "Home")))
        .collect();
    assert_eq!(rows, want);
}

#[test]
fn rows_carry_their_position_and_the_count() {
    let mut f = fixture();
    let list = f.app.node(&pane()).id;
    let ids = NAMES.map(|n| f.app.node(&row(n)).id);
    let tree = f.app.tree().clone();
    let node = |id: NodeId| &tree.nodes.iter().find(|(i, _)| *i == id).expect("a node").1;
    assert_eq!(node(list).size_of_set(), Some(4));
    for (index, id) in ids.into_iter().enumerate() {
        assert_eq!(node(id).position_in_set(), Some(index), "{index}");
    }
}

#[test]
fn visible_title_is_read_once() {
    let mut f = fixture();
    assert_eq!(f.app.nodes(&Finder::label("Gallery")).len(), 1);
    // Every button says its name: the area around a pane over the content is none.
    for width in [WIDTH as f32, NARROW] {
        resize(&mut f, width);
        let tree = f.app.tree().clone();
        let buttons = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Button);
        let names: Vec<_> = buttons.map(|(_, n)| n.label()).collect();
        assert_eq!(names, [Some("Sidebar"), Some("Inside")], "{width}");
    }
    resize(&mut f, WIDTH as f32);
    // The pane's parts are no nodes of their own: each row is read once, as a row.
    for name in NAMES {
        assert_eq!(f.app.nodes(&Finder::label(name)).len(), 1, "{name}");
    }
    let labels = f.app.nodes(&Finder::role(Role::Label)).len();
    assert_eq!(labels, 0, "no text of the pane is a node");
}

#[test]
fn rows_open_by_click_enter_and_space() {
    let mut f = fixture();
    tap(&mut f.app, &row("List"));
    assert_eq!(*f.opened.borrow(), [1], "a tap");
    f.app.accessibility_click(&row("Lab"));
    f.app.settle();
    assert_eq!(*f.opened.borrow(), [1, 3], "a screen reader's click");
    assert_eq!(selected_row(&mut f.app), ["Lab"]);
    assert!(press(&mut f.app, Key::Tab), "enters at Lab");
    assert!(press(&mut f.app, Key::Up));
    assert!(press(&mut f.app, Key::Enter));
    f.app.settle();
    assert_eq!(f.opened.borrow().last(), Some(&2), "Enter");
    assert!(press(&mut f.app, Key::Up));
    assert!(press(&mut f.app, Key::Char(' ')));
    f.app.settle();
    assert_eq!(f.opened.borrow().last(), Some(&1), "Space");
}

#[test]
fn arrow_keys_move_focus_without_opening() {
    let mut f = fixture();
    assert!(press(&mut f.app, Key::Tab));
    for name in ["List", "Text"] {
        assert!(press(&mut f.app, Key::Down));
        let want = f.app.node(&row(name)).id;
        assert_eq!(focused(&mut f.app), want, "{name}");
    }
    assert!(f.opened.borrow().is_empty());
    assert_eq!(selected_row(&mut f.app), ["Home"]);
}

#[test]
fn arrow_keys_stay_inside_the_sidebar() {
    let mut f = fixture();
    assert!(press(&mut f.app, Key::Tab));
    let (home, lab) = (f.app.node(&row("Home")).id, f.app.node(&row("Lab")).id);
    assert_eq!(focused(&mut f.app), home);
    assert!(!press(&mut f.app, Key::Up), "stops at the first");
    assert_eq!(focused(&mut f.app), home);
    for _ in 0..3 {
        assert!(press(&mut f.app, Key::Down));
    }
    assert_eq!(focused(&mut f.app), lab);
    assert!(!press(&mut f.app, Key::Down), "stops at the last");
    assert_eq!(focused(&mut f.app), lab);
}

#[test]
fn tab_moves_from_a_row_into_content() {
    let mut f = fixture();
    let selected = f.selected;
    f.app.update(|| selected.set(2));
    f.app.settle();
    let (text_row, button) = (f.app.node(&row("Text")).id, f.app.node(&toggle()).id);
    assert!(press(&mut f.app, Key::Tab));
    assert_eq!(focused(&mut f.app), text_row, "enters at the selected row");
    assert!(press(&mut f.app, Key::Tab));
    assert_eq!(focused(&mut f.app), button, "leaves in one step");
    assert!(press_with(&mut f.app, Key::Tab, SHIFT));
    assert_eq!(focused(&mut f.app), text_row, "Shift+Tab enters there too");
}

#[test]
fn opening_writes_selected_then_calls_on_open() {
    let seen: Rc<Cell<Option<usize>>> = Rc::default();
    let slot: Rc<Cell<Option<Signal<usize>>>> = Rc::default();
    let (log, keep) = (seen.clone(), slot.clone());
    let mut app = TestApp::from_config(window(600), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let selected = signal(0_usize);
            keep.set(Some(selected));
            let pane = own_pane(cx);
            sidebar("Gallery", selected, pane, "Sidebar", text("Page"))
                .row("Home", |r| r)
                .row("List", |r| r)
                .on_open(move |index| {
                    assert_eq!(index, 1);
                    log.set(Some(selected.get_untracked()));
                })
                .build(cx)
        }
    });
    tap(&mut app, &row("List"));
    assert_eq!(
        seen.get(),
        Some(1),
        "`selected` was written before the call"
    );
}

#[test]
fn reopening_the_selected_row_calls_on_open() {
    let mut f = fixture();
    tap(&mut f.app, &row("Home"));
    tap(&mut f.app, &row("Home"));
    assert_eq!(*f.opened.borrow(), [0, 0]);
}

#[test]
fn index_past_the_last_selects_no_row() {
    let mut f = fixture();
    let selected = f.selected;
    f.app.update(|| selected.set(4));
    f.app.settle();
    assert!(selected_row(&mut f.app).is_empty());
    let home = f.app.node(&row("Home")).id;
    assert!(press(&mut f.app, Key::Tab));
    assert_eq!(focused(&mut f.app), home, "Tab enters at the first row");
}

#[test]
fn hover_shows_the_fill_and_never_opens() {
    let mut f = fixture_in(Look::new(marked));
    let (x, y) = f.app.node(&row("List")).middle_dp();
    assert!(filled(&f.app, HOVER).is_empty());
    f.app.hover(x, y);
    f.app.settle();
    let lit = filled(&f.app, faded(HOVER, HOVER_SHARE));
    assert_eq!(lit.len(), 1, "the hovered row alone");
    assert_eq!(lit[0].radii, [STYLE.row_radius; 4]);
    assert!(f.opened.borrow().is_empty());
    assert_eq!(selected_row(&mut f.app), ["Home"]);
    f.app.hover_end();
    f.app.settle();
    assert!(filled(&f.app, faded(HOVER, HOVER_SHARE)).is_empty());
}

/// A finger or the mouse's button goes down on the middle of `find`.
fn hold(app: &mut TestApp, find: &Finder) {
    let (x, y) = app.node(find).middle_dp();
    let now = app.now_ns();
    app.app_mut()
        .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, now));
    // A row in a scroll view shows a press late, so a scroll does not flash it.
    app.advance_ms(200);
    app.settle();
}

#[test]
fn selected_row_keeps_its_fill_under_hover() {
    let mut f = fixture_in(Look::new(marked));
    let (x, y) = f.app.node(&row("Home")).middle_dp();
    f.app.hover(x, y);
    assert!(!f.app.frame(), "a fill that is not seen draws no frame");
    assert_eq!(filled(&f.app, SELECTED).len(), 1, "hovered");
    assert!(filled(&f.app, faded(HOVER, HOVER_SHARE)).is_empty());
    hold(&mut f.app, &row("Home"));
    assert_eq!(filled(&f.app, SELECTED).len(), 1, "pressed");
    assert!(filled(&f.app, FILL_PRESSED).is_empty());
}

#[test]
fn pressed_row_shows_the_pressed_fill() {
    let mut f = fixture_in(Look::new(marked));
    hold(&mut f.app, &row("Lab"));
    assert_eq!(filled(&f.app, FILL_PRESSED).len(), 1);
    assert_eq!(filled(&f.app, SELECTED).len(), 1, "Home is still selected");
    assert!(f.opened.borrow().is_empty(), "a press opens on its release");
}

/// The borders drawn in `color` with no fill.
fn rings(app: &TestApp, color: Rgba) -> Vec<QuadInstance> {
    quads(app)
        .into_iter()
        .filter(|q| q.fill[3] == 0.0 && q.border_width > 0.0 && q.border == premul(color))
        .collect()
}

#[test]
fn focused_row_draws_the_look_ring_inside() {
    let mut f = fixture_in(Look::new(marked));
    assert!(press(&mut f.app, Key::Tab));
    // The selected row may be filled with the ring's own colour: its ring takes its label's.
    for (name, color, other) in [
        ("Home", ON_SELECTED, ROW_FOCUS),
        ("List", ROW_FOCUS, ON_SELECTED),
    ] {
        f.app.settle();
        let [x0, y0, x1, y1] = bounds(&mut f.app, &row(name)).map(|v| v as f32);
        let ring = rings(&f.app, color);
        assert_eq!(ring.len(), 1, "{name}");
        assert_eq!(ring[0].border_width, RING_WIDTH, "{name}");
        assert_eq!(ring[0].bounds, [x0, y0, x1 - x0, y1 - y0], "{name}");
        assert_eq!(ring[0].radii, [STYLE.row_radius; 4], "{name}");
        assert!(rings(&f.app, other).is_empty(), "{name}: one ring");
        assert!(press(&mut f.app, Key::Down));
    }
}

#[test]
fn selected_row_ring_meets_three_to_one() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let theme = SOFT.theme(input(dark, density));
            let c = theme.colors;
            let selected = contrast(c.on_sidebar_selected, c.sidebar_selected);
            assert_eq!(theme.controls.sidebar.focus_role, ColorRole::Focus);
            let other = contrast(c.focus, c.chrome);
            assert!(selected >= 3.0 && other >= 3.0, "{selected:.2} {other:.2}");
        }
    }
}

#[test]
fn a_short_pane_scrolls_to_the_focused_row() {
    let mut f = fixture_with(SOFT, Density::Compact, 110);
    assert!(!f.app.shows(&row("Lab")), "below the fold");
    assert!(press(&mut f.app, Key::Tab));
    for _ in 0..3 {
        press(&mut f.app, Key::Down);
        f.app.settle();
    }
    let [_, y0, _, y1] = bounds(&mut f.app, &row("Lab"));
    assert!(y0 >= 0.0 && y1 <= 110.0, "in view: {y0} to {y1}");
    assert_eq!(focused(&mut f.app), f.app.node(&row("Lab")).id);
}

#[test]
fn tab_leaves_a_short_pane_in_one_step() {
    let mut f = fixture_with(SOFT, Density::Compact, 110);
    let button = f.app.node(&toggle()).id;
    assert!(press(&mut f.app, Key::Tab));
    let home = f.app.node(&row("Home")).id;
    assert_eq!(focused(&mut f.app), home);
    assert!(press(&mut f.app, Key::Tab));
    f.app.settle();
    assert_eq!(focused(&mut f.app), button, "the rows below are not paged");
    assert!(press_with(&mut f.app, Key::Tab, SHIFT));
    f.app.settle();
    assert_eq!(focused(&mut f.app), home);
}

#[test]
fn tab_enters_short_pane_at_hidden_row() {
    let mut f = fixture_with(SOFT, Density::Compact, 110);
    let selected = f.selected;
    f.app.update(|| selected.set(3));
    f.app.settle();
    assert!(!f.app.shows(&row("Lab")), "below the fold");
    assert!(press(&mut f.app, Key::Tab));
    f.app.settle();
    let lab = f.app.node(&row("Lab"));
    assert_eq!(focused(&mut f.app), lab.id, "the selected row, in view");
    assert!(lab.bounds_dp.y0 >= 0.0 && lab.bounds_dp.y1 <= 110.0);
}

#[test]
fn arrows_reach_every_row_of_a_short_pane() {
    for height in 70..=150 {
        let mut f = fixture_with(SOFT, Density::Compact, height);
        assert!(press(&mut f.app, Key::Tab), "{height}");
        for (key, names) in [
            (Key::Down, ["List", "Text", "Lab"]),
            (Key::Up, ["Text", "List", "Home"]),
        ] {
            for name in names {
                assert!(press(&mut f.app, key), "{height}: to {name}");
                f.app.settle();
                let want = f.app.node(&row(name)).id;
                assert_eq!(focused(&mut f.app), want, "{height}: {name}");
            }
        }
    }
}

// ---- rows ----

/// A pane whose first row has an icon and whose second has none.
fn icon_app() -> TestApp {
    let mut app = TestApp::from_config(window(600), || {
        |cx: &mut BuildCx| -> ElementId {
            set_look(Look::new(marked));
            let (selected, pane) = (signal(1_usize), own_pane(cx));
            sidebar("Gallery", selected, pane, "Sidebar", text("Page"))
                .row("A", |r| r.icon(icons::HOUSE))
                .row("B", |r| r.icon(icons::LIST))
                .row("C", |r| r)
                .build(cx)
        }
    });
    app.app_mut().set_density(Density::Compact);
    app.settle();
    app
}

#[test]
fn row_icon_draws_and_is_hidden() {
    let mut app = icon_app();
    // The icon in its own role, and on the selected row in the label's.
    let first = glyphs_in(&mut app, &row("A"));
    assert_eq!(first, [premul(SIDEBAR_ICON), premul(ON_CHROME)]);
    assert_eq!(glyphs_in(&mut app, &row("B")), [premul(ON_SELECTED); 2]);
    assert!(app.nodes(&Finder::role(Role::Image)).is_empty());
    assert_eq!(app.nodes(&Finder::label("A")).len(), 1);
}

/// The width and height of the glyph boxes drawn inside `find`'s box in `color`.
fn glyph_sizes(app: &mut TestApp, find: &Finder, color: Rgba) -> Vec<[f32; 2]> {
    let [x0, y0, x1, y1] = bounds(app, find).map(|v| v as f32);
    testing::instances(app.scene())
        .glyphs
        .iter()
        .filter(|g| g.color == premul(color) && g.bounds[0] >= x0 && g.bounds[0] < x1)
        .filter(|g| g.bounds[1] >= y0 && g.bounds[1] < y1)
        .map(|g| [g.bounds[2], g.bounds[3]])
        .collect()
}

#[test]
fn row_icon_follows_label_line_and_font_scale() {
    /// A label on a line of 34 dp, far from the 20 dp an icon is made at.
    fn tall(input: LookInput) -> Theme {
        let mut theme = marked(input);
        theme.type_scale.label = crate::TypeStyle::new(14.0, 34.0 / 14.0);
        theme
    }
    let mut app = icon_app();
    app.update(|| set_look(Look::new(tall)));
    app.settle();
    let line = 34.0;
    let mut last = 0.0;
    for scale in [1.0, 2.0] {
        app.app_mut().set_font_scale(scale);
        app.settle();
        let [size] = glyph_sizes(&mut app, &row("A"), SIDEBAR_ICON)[..] else {
            panic!("one icon");
        };
        // The drawn strokes fill most of the icon's square and never pass it.
        let side = line * scale;
        assert!(
            size[1] <= side + 2.0 && size[1] > side * 0.6,
            "{size:?} in {side}"
        );
        assert!(size[1] > last, "it grows with the label");
        last = size[1];
    }
}

#[test]
fn title_starts_where_the_labels_do() {
    let mut f = fixture_in(Look::new(marked));
    let glyphs = testing::instances(f.app.scene()).glyphs;
    let first = |color: Rgba, above: f32| {
        glyphs
            .iter()
            .filter(|g| g.color == premul(color) && g.bounds[1] < above)
            .map(|g| g.bounds[0])
            .fold(f32::MAX, f32::min)
    };
    let [x0, y0, ..] = bounds(&mut f.app, &row("Home")).map(|v| v as f32);
    let title = first(ON_CHROME_MUTED, y0);
    let label = first(ON_SELECTED, HEIGHT as f32);
    assert!((title - label).abs() <= 2.0, "{title} and {label}");
    assert!(title > x0, "inside the row's own padding");
}

#[test]
fn focused_row_shows_no_hover_fill() {
    let mut f = fixture_in(Look::new(marked));
    let (x, y) = f.app.node(&row("List")).middle_dp();
    f.app.hover(x, y);
    f.app.settle();
    let lit = faded(HOVER, HOVER_SHARE);
    assert_eq!(filled(&f.app, lit).len(), 1);
    press(&mut f.app, Key::Tab);
    press(&mut f.app, Key::Down);
    f.app.settle();
    assert_eq!(rings(&f.app, ROW_FOCUS).len(), 1, "the ring is on it");
    assert!(filled(&f.app, lit).is_empty(), "and no fill under it");
    press(&mut f.app, Key::Down);
    f.app.settle();
    assert_eq!(filled(&f.app, lit).len(), 1, "the pointer is still there");
}

#[test]
fn panel_cuts_what_the_page_draws_past_it() {
    let mut app = TestApp::from_config(window(600), || {
        |cx: &mut BuildCx| -> ElementId {
            set_look(Look::new(marked));
            let page = |cx: &mut BuildCx| -> ElementId {
                let (moved, e) = (cx.element(), cx.element());
                cx.set_children(moved, &[e]);
                cx.bind_layout(e, || framebind_core::LayoutStyle {
                    height: framebind_core::Dimension::Dp(40.0),
                    ..framebind_core::LayoutStyle::default()
                });
                cx.bind_visual(e, || {
                    framebind_core::Visual::default().background(LIFT_LINE)
                });
                cx.bind_transform(moved, || framebind_core::Transform::translate(-60.0, 0.0));
                moved
            };
            let (selected, pane) = (signal(0_usize), own_pane(cx));
            let view = sidebar("Gallery", selected, pane, "Sidebar", page).row("Home", |r| r);
            column((view,)).build(cx)
        }
    });
    app.settle();
    let panel = filled(&app, CARD)[0].bounds;
    let page = filled(&app, LIFT_LINE);
    assert_eq!(page.len(), 1);
    assert!(page[0].bounds[0] < panel[0], "it slides over the pane");
    assert!(page[0].clip[0] >= panel[0], "and is cut at the panel");
}

#[test]
fn row_without_icon_draws_none() {
    let mut app = icon_app();
    assert_eq!(glyphs_in(&mut app, &row("C")), [premul(ON_CHROME)]);
}

// ---- the pane that hides and shows ----

#[test]
fn button_and_shortcut_hide_and_show_the_pane() {
    let mut f = fixture();
    let (wanted, pane_handle) = (f.wanted, f.pane);
    let is_shown = |f: &mut Fixture| {
        let (wanted, shows) = f
            .app
            .update(|| (wanted.get_untracked(), pane_handle.is_shown()));
        assert_eq!(wanted, shows, "a window with room shows what is wanted");
        wanted
    };
    tap(&mut f.app, &toggle());
    assert!(!is_shown(&mut f));
    assert!(!f.app.shows(&pane()));
    tap(&mut f.app, &toggle());
    assert!(f.app.shows(&pane()));
    assert!(hide_by_key(&mut f.app), "the key is taken");
    f.app.settle();
    assert!(!is_shown(&mut f) && !f.app.shows(&pane()));
    assert!(hide_by_key(&mut f.app), "and from a hidden pane");
    f.app.settle();
    assert!(is_shown(&mut f) && f.app.shows(&pane()));
}

#[test]
fn hidden_pane_gives_content_the_full_width() {
    let mut f = fixture_in(Look::new(marked));
    let panel = |f: &Fixture| {
        let found = filled(&f.app, CARD);
        assert_eq!(found.len(), 1, "one panel");
        found[0].bounds
    };
    let beside = STYLE.width + 2.0 * STYLE.pane_inset;
    let (w, h, inset) = (WIDTH as f32, HEIGHT as f32, STYLE.content_inset);
    let tall = h - 2.0 * inset;
    assert_eq!(panel(&f), [beside, inset, w - beside - inset, tall]);
    tap(&mut f.app, &toggle());
    assert_eq!(
        panel(&f),
        [inset, inset, w - 2.0 * inset, tall],
        "inset at both sides"
    );
}

#[test]
fn hidden_pane_leaves_tree_and_focus_order() {
    let mut f = fixture_in(Look::new(marked));
    // The focus is on a row when the pane goes.
    assert!(press(&mut f.app, Key::Tab));
    assert!(press(&mut f.app, Key::Down));
    assert!(hide_by_key(&mut f.app));
    f.app.settle();
    assert!(f.app.nodes(&Finder::role(Role::ListItem)).is_empty());
    assert!(!f.app.shows(&pane()));
    assert!(filled(&f.app, SELECTED).is_empty() && filled(&f.app, PANE).is_empty());
    press(&mut f.app, Key::Enter);
    assert!(f.opened.borrow().is_empty(), "a hidden row opens nothing");
    f.app.tap_at(60.0, 60.0);
    assert!(f.opened.borrow().is_empty(), "nor does a tap where it was");
    let (button, inside) = (
        f.app.node(&toggle()).id,
        f.app.node(&Finder::label("Inside")).id,
    );
    assert!(press(&mut f.app, Key::Tab));
    assert_eq!(focused(&mut f.app), button);
    assert!(press(&mut f.app, Key::Tab));
    assert_eq!(focused(&mut f.app), inside);
    press(&mut f.app, Key::Tab);
    assert_ne!(focused(&mut f.app), inside, "it wraps or leaves");
    assert!(f.app.nodes(&Finder::role(Role::ListItem)).is_empty());
}

#[test]
fn sidebar_button_is_labelled_and_toggled() {
    let mut f = fixture();
    let toggled = |f: &mut Fixture| {
        let id = f.app.node(&toggle()).id;
        let tree = f.app.tree().clone();
        tree.nodes
            .iter()
            .find(|(i, _)| *i == id)
            .and_then(|(_, n)| n.toggled())
    };
    assert_eq!(toggled(&mut f), Some(accesskit::Toggled::True));
    tap(&mut f.app, &toggle());
    assert_eq!(toggled(&mut f), Some(accesskit::Toggled::False));
}

#[test]
fn sidebar_button_draws_a_quiet_icon() {
    for (density, dark) in [(Density::Compact, false), (Density::Touch, true)] {
        let mut f = fixture_with(SOFT, density, 600);
        f.app.app_mut().set_system_dark(dark);
        f.app.settle();
        let theme = SOFT.theme(input(dark, density));
        let icon = glyphs_in(&mut f.app, &toggle());
        assert_eq!(icon, [premul(theme.colors.icon)], "no accent");
        let side = theme.type_scale.get(TypeRole::Label).line_dp();
        let [x0, y0, x1, y1] = bounds(&mut f.app, &toggle()).map(|v| v as f32);
        let drawn = testing::instances(f.app.scene())
            .glyphs
            .into_iter()
            .find(|g| g.bounds[0] >= x0 && g.bounds[0] < x1 && g.bounds[1] >= y0)
            .expect("the icon");
        assert!(drawn.bounds[2] <= side && drawn.bounds[1] < y1, "{side}");
    }
}

#[test]
fn toggle_builds_nothing() {
    let mut f = fixture();
    let (elements, nodes) = {
        let c = f.app.counts();
        (c.live_elements, c.live_reactive_nodes)
    };
    let measured = f.app.counts().measure_calls;
    for _ in 0..2 {
        assert!(hide_by_key(&mut f.app));
        f.app.settle();
        let c = f.app.counts();
        assert_eq!((c.live_elements, c.live_reactive_nodes), (elements, nodes));
        assert_eq!(c.measure_calls, measured, "no text is measured again");
    }
    assert_eq!(f.builds.get(), 1);
}

// ---- a window too narrow for the pane ----

/// The width of a window that has no room for the pane.
const NARROW: f32 = 500.0;

fn resize(f: &mut Fixture, width: f32) {
    let (w, h) = (width as u32, HEIGHT as u32);
    f.app.app_mut().set_viewport(w, h, 1.0);
    f.app.settle();
}

/// The fixture in a narrow window, with the pane over the page when `over`.
fn narrow(look: Look, over: bool) -> Fixture {
    let mut f = fixture_in(look);
    resize(&mut f, NARROW);
    if over {
        tap(&mut f.app, &toggle());
        assert!(f.app.shows(&pane()), "shown over the page");
    }
    f
}

#[test]
fn narrow_window_hides_the_pane_and_builds_nothing() {
    let mut f = fixture();
    let inside = Finder::label("Inside");
    let id = f.app.node(&inside).id;
    f.app.app_mut().accessibility_tree();
    for width in [MIN_WIDTH_WITH_SIDEBAR_DP - 1.0, MIN_WIDTH_WITH_SIDEBAR_DP] {
        let before = f.app.counts();
        resize(&mut f, width);
        let now = f.app.counts();
        assert_eq!(
            (now.live_elements, now.live_reactive_nodes),
            (before.live_elements, before.live_reactive_nodes),
            "{width}"
        );
        let fits = width >= MIN_WIDTH_WITH_SIDEBAR_DP;
        assert_eq!(f.app.shows(&pane()), fits, "{width}");
        assert_eq!(f.app.node(&inside).id, id, "{width}: the same page");
        let start = bounds(&mut f.app, &toggle())[0];
        assert_eq!(start < 236.0, !fits, "{width}: the page has the room");
        f.app.assert_steady();
    }
    assert_eq!(f.builds.get(), 1);
}

#[test]
fn widening_shows_what_the_person_wants() {
    for wanted in [true, false] {
        let mut f = fixture();
        let signal = f.wanted;
        f.app.update(|| signal.set(wanted));
        resize(&mut f, NARROW);
        tap(&mut f.app, &toggle());
        let now = f.app.update(|| signal.get_untracked());
        assert_eq!(now, wanted, "a look over the page is no wish");
        assert!(f.app.shows(&pane()));
        resize(&mut f, WIDTH as f32);
        assert_eq!(f.app.shows(&pane()), wanted);
        resize(&mut f, NARROW);
        assert!(!f.app.shows(&pane()), "and it is not over the page again");
    }
}

#[test]
fn pane_over_the_page_moves_nothing() {
    let mut f = narrow(Look::new(marked), false);
    let page = filled(&f.app, CARD)[0].bounds;
    tap(&mut f.app, &toggle());
    assert_eq!(filled(&f.app, CARD)[0].bounds, page, "the page stays");
    let over = filled(&f.app, PANE);
    let (inset, h) = (STYLE.pane_inset, HEIGHT as f32);
    assert_eq!(over.len(), 1);
    assert_eq!(over[0].bounds, [inset, inset, STYLE.width, h - 2.0 * inset]);
    assert_eq!(over[0].radii, [STYLE.pane_radius; 4], "its own corners");
    let shadows = testing::instances(f.app.scene()).shadows;
    let lifted = shadows
        .iter()
        .filter(|s| s.color == premul(OVER_SHADOW.color))
        .count();
    assert_eq!(lifted, 1, "the look's overlay level");
    // Beside the page it is flat.
    resize(&mut f, WIDTH as f32);
    let shadows = testing::instances(f.app.scene()).shadows;
    assert!(shadows.iter().all(|s| s.color != premul(OVER_SHADOW.color)));
}

#[test]
fn rows_stay_put_over_the_page() {
    for density in [Density::Touch, Density::Compact] {
        let mut f = fixture_with(SOFT, density, 600);
        let home = bounds(&mut f.app, &row("Home"));
        resize(&mut f, NARROW);
        tap(&mut f.app, &toggle());
        assert_eq!(bounds(&mut f.app, &row("Home")), home, "{density:?}");
    }
}

#[test]
fn pane_over_the_page_says_its_name_once() {
    let mut f = narrow(SOFT, true);
    let id = f.app.node(&pane()).id;
    let tree = f.app.tree().clone();
    let (_, n) = tree.nodes.iter().find(|(i, _)| *i == id).expect("the pane");
    assert!(n.is_modal(), "the name is the modal pane's");
    let list = f.app.nodes(&Finder::role(Role::List));
    assert_eq!(list.len(), 1, "with the rows' list in it");
    assert_eq!(f.app.nodes(&Finder::role(Role::ListItem)).len(), 4);
    tap(&mut f.app, &toggle());
    resize(&mut f, WIDTH as f32);
    let beside = f.app.node(&pane().and_role(Role::List)).id;
    assert_ne!(beside, id, "beside it the list has it");
}

#[test]
fn pane_over_the_page_is_drawn_above_it() {
    let f = narrow(Look::new(marked), true);
    let order = quads(&f.app);
    let at = |color: Rgba| {
        let want = premul(color);
        order
            .iter()
            .rposition(|q| (0..4).all(|i| close_to(q.fill[i], want[i], 1e-4)))
            .expect("drawn")
    };
    assert!(at(PANE) > at(CARD), "the pane after the page");
    assert!(at(SELECTED) > at(PANE), "and its rows after it");
}

#[test]
fn pane_over_the_page_holds_the_focus() {
    let mut f = narrow(SOFT, false);
    let selected = f.selected;
    f.app.update(|| selected.set(2));
    // The page's second stop has the focus when the pane comes.
    press(&mut f.app, Key::Tab);
    press(&mut f.app, Key::Tab);
    let inside = f.app.node(&Finder::label("Inside")).id;
    assert_eq!(focused(&mut f.app), inside);
    assert!(hide_by_key(&mut f.app));
    f.app.settle();
    let row_id = f.app.node(&row("Text")).id;
    assert_eq!(focused(&mut f.app), row_id, "on the selected row");
    assert!(!f.app.shows(&Finder::label("Inside")), "the page is behind");
    // Tab stays in the pane: its button, and back to the rows.
    let button = f.app.node(&toggle()).id;
    for want in [button, row_id, button] {
        assert!(press(&mut f.app, Key::Tab));
        assert_eq!(focused(&mut f.app), want);
    }
    assert!(hide_by_key(&mut f.app), "the key closes it too");
    f.app.settle();
    assert!(!f.app.shows(&pane()));
    assert_eq!(focused(&mut f.app), inside, "back where it was");
}

/// Something a person does to the window.
type Act<'a> = &'a dyn Fn(&mut Fixture);

#[test]
fn every_way_out_closes_the_pane() {
    let outside = |f: &mut Fixture| f.app.tap_at(400.0, 300.0);
    let button = |f: &mut Fixture| f.app.tap(&toggle());
    let back = |f: &mut Fixture| {
        assert!(f.app.app().can_go_back());
        assert!(f.app.app_mut().back(BackEvent::Invoked));
    };
    let key = |f: &mut Fixture| assert!(hide_by_key(&mut f.app));
    let escape = |f: &mut Fixture| assert!(press(&mut f.app, Key::Escape), "taken");
    let ways: [(&str, Act); 5] = [
        ("outside", &outside),
        ("button", &button),
        ("back", &back),
        ("key", &key),
        ("escape", &escape),
    ];
    for (name, close) in ways {
        let mut f = narrow(SOFT, true);
        close(&mut f);
        f.app.settle();
        assert!(!f.app.shows(&pane()), "{name}");
        assert!(f.opened.borrow().is_empty(), "{name}: opens nothing");
        assert!(
            !f.app.app().can_go_back(),
            "{name}: Back is the app's again"
        );
        // It comes again, as often as it is asked.
        tap(&mut f.app, &toggle());
        assert!(f.app.shows(&pane()), "{name}");
    }
}

#[test]
fn row_over_the_page_opens_and_closes() {
    let mut f = narrow(SOFT, true);
    tap(&mut f.app, &row("Lab"));
    assert_eq!(*f.opened.borrow(), [3]);
    assert!(!f.app.shows(&pane()));
    tap(&mut f.app, &toggle());
    assert_eq!(selected_row(&mut f.app), ["Lab"]);
}

#[test]
fn touch_outside_the_pane_reaches_no_page() {
    let taps = Rc::new(Cell::new(0));
    let count = taps.clone();
    let mut app = TestApp::from_config(window(600), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let pane = SidebarPane::new(cx, signal(true));
            let count = count.clone();
            let page = column((
                sidebar_button("Sidebar", pane),
                button("A wide button, under the pane and past it")
                    .on_tap(move || count.set(count.get() + 1)),
            ));
            sidebar("Gallery", signal(0_usize), pane, "Sidebar", page)
                .row("Home", |r| r)
                .build(cx)
        }
    });
    app.app_mut().set_viewport(NARROW as u32, 600, 1.0);
    app.settle();
    let wide = Finder::label("A wide button, under the pane and past it");
    let [_, y0, x1, y1] = bounds(&mut app, &wide);
    assert!(x1 > 246.0, "it reaches past the pane: {x1}");
    let (x, y) = ((x1 - 3.0) as f32, ((y0 + y1) / 2.0) as f32);
    tap(&mut app, &toggle());
    app.tap_at(x, y);
    app.settle();
    assert_eq!(taps.get(), 0, "the tap only closed the pane");
    assert!(!app.shows(&pane()));
    app.tap_at(x, y);
    assert_eq!(taps.get(), 1);
}

#[test]
fn toggling_over_the_page_leaves_nothing_behind() {
    let mut f = narrow(SOFT, false);
    let counts = |f: &Fixture| {
        let c = f.app.counts();
        (c.live_elements, c.live_reactive_nodes)
    };
    let before = counts(&f);
    for _ in 0..3 {
        tap(&mut f.app, &toggle());
        f.app.assert_steady();
        tap(&mut f.app, &toggle());
        assert_eq!(counts(&f), before);
    }
    f.app.assert_steady();
    assert_eq!(f.builds.get(), 1);
}

#[test]
fn window_drags_leave_nothing_behind() {
    let mut f = fixture();
    let counts = |f: &Fixture| {
        let c = f.app.counts();
        (c.live_elements, c.live_reactive_nodes)
    };
    let before = counts(&f);
    for width in [NARROW, WIDTH as f32, 639.0, 640.0, NARROW, WIDTH as f32] {
        resize(&mut f, width);
        if width < MIN_WIDTH_WITH_SIDEBAR_DP {
            // Over the page when the window gets its room back.
            tap(&mut f.app, &toggle());
        } else {
            assert_eq!(counts(&f), before, "{width}");
        }
    }
    assert!(!f.app.app().can_go_back(), "no Back of the pane is left");
}

// ---- a dialog of the page ----

/// Whether a dialog is open, and the selected row.
type Choice = (Signal<bool>, Signal<usize>);

/// A window whose sidebar's content is the button of the pane over a page with a dialog.
struct DialogFixture {
    app: TestApp,
    open: Signal<bool>,
    selected: Signal<usize>,
}

fn dialog_fixture(width: f32) -> DialogFixture {
    let slot: Rc<Cell<Option<Choice>>> = Rc::default();
    let keep = slot.clone();
    let mut app = TestApp::from_config(window(600), move || {
        move |cx: &mut BuildCx| -> ElementId {
            set_look(Look::new(marked));
            let (open, selected, pane) = (signal(false), signal(0_usize), own_pane(cx));
            keep.set(Some((open, selected)));
            let covered = column((
                button("Beneath").on_tap(|| {}),
                // A tap on the scrim, which covers the pane too, changes nothing.
                dialog(open, "Sure?", text("It goes")).dismissible(false),
            ))
            .grow(1.0);
            let page = column((sidebar_button("Sidebar", pane), covered)).grow(1.0);
            sidebar("Gallery", selected, pane, "Sidebar", page)
                .row("Home", |r| r)
                .row("List", |r| r)
                .build(cx)
        }
    });
    app.app_mut().set_density(Density::Compact);
    app.app_mut().set_viewport(width as u32, 600, 1.0);
    app.settle();
    let (open, selected) = slot.get().expect("built");
    DialogFixture {
        app,
        open,
        selected,
    }
}

impl DialogFixture {
    fn show_dialog(&mut self, shows: bool) {
        let open = self.open;
        self.app.update(|| open.set(shows));
        self.app.settle();
    }

    /// Opens the dialog and taps a point before a frame paints it: the tap is aimed at what the last
    /// frame showed, so it lands beside the dialog's page.
    fn open_and_tap_at_once(&mut self, (x, y): (f32, f32)) {
        let open = self.open;
        self.app.update(|| open.set(true));
        self.app.tap_at(x, y);
        self.app.settle();
    }

    fn selected(&mut self) -> usize {
        let selected = self.selected;
        self.app.update(|| selected.get_untracked())
    }

    /// Holds a finger on a point for long enough to show a press, and lifts it. Nothing may change on
    /// screen.
    fn press_at(&mut self, (x, y): (f32, f32)) {
        let fills = |app: &TestApp| quads(app).iter().map(|q| q.fill).collect::<Vec<_>>();
        let before = fills(&self.app);
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let now = self.app.now_ns();
            let event = PointerEvent::touch(phase, 0, x, y, now);
            self.app.app_mut().pointer(event);
            self.app.advance_ms(200);
            self.app.settle();
            assert_eq!(fills(&self.app), before, "no pressed look");
        }
    }
}

#[test]
fn rows_wait_while_a_dialog_shows() {
    let mut f = dialog_fixture(WIDTH as f32);
    let list = f.app.node(&row("List")).middle_dp();
    f.open_and_tap_at_once(list);
    assert_eq!(f.selected(), 0);
    f.press_at(list);
    assert_eq!(f.selected(), 0);
    assert!(f.app.shows(&Finder::label("Sure?")), "the dialog stays");
    f.show_dialog(false);
    f.app.tap_at(list.0, list.1);
    assert_eq!(f.selected(), 1);
}

#[test]
fn button_waits_while_a_dialog_shows() {
    for width in [WIDTH as f32, NARROW] {
        let mut f = dialog_fixture(width);
        let beside = f.app.shows(&pane());
        let at = f.app.node(&toggle()).middle_dp();
        f.open_and_tap_at_once(at);
        let before = focused(&mut f.app);
        f.press_at(at);
        assert!(!hide_by_key(&mut f.app), "{width}: nor does the key");
        f.app.settle();
        assert_eq!(focused(&mut f.app), before, "{width}: in the dialog");
        f.show_dialog(false);
        assert_eq!(
            f.app.shows(&pane()),
            beside,
            "{width}: the pane is as it was"
        );
        f.app.tap_at(at.0, at.1);
        f.app.settle();
        assert_eq!(f.app.shows(&pane()), !beside, "{width}");
    }
}

#[test]
fn sidebar_inside_a_dialog_works() {
    let slot: Rc<Cell<Option<Signal<usize>>>> = Rc::default();
    let keep = slot.clone();
    let mut app = TestApp::from_config(window(600), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let (selected, pane) = (signal(0_usize), own_pane(cx));
            keep.set(Some(selected));
            let page = column((sidebar_button("Sidebar", pane), text("Page")));
            let inside = sidebar("Gallery", selected, pane, "Sidebar", page)
                .row("Home", |r| r)
                .row("List", |r| r);
            column((dialog(signal(true), "Settings", inside),))
                .grow(1.0)
                .build(cx)
        }
    });
    app.settle();
    tap(&mut app, &row("List"));
    let selected = slot.get().expect("built");
    assert_eq!(app.update(|| selected.get_untracked()), 1);
    tap(&mut app, &toggle());
    assert!(!app.shows(&pane()), "and so does its button");
}

#[test]
fn dialog_of_a_covered_page_holds_nothing() {
    let slot: Rc<Cell<Option<(crate::Navigator, Choice)>>> = Rc::default();
    let keep = slot.clone();
    let mut app = TestApp::from_config(window(600), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let (open, selected, pane) = (signal(false), signal(0_usize), own_pane(cx));
            let (nav, screens) = crate::navigator(move |_| {
                column((dialog(open, "Sure?", text("It goes")),)).grow(1.0)
            });
            keep.set(Some((nav, (open, selected))));
            sidebar("Gallery", selected, pane, "Sidebar", screens)
                .row("Home", |r| r)
                .row("List", |r| r)
                .build(cx)
        }
    });
    app.settle();
    let (x, y) = app.node(&row("List")).middle_dp();
    let (nav, (open, selected)) = slot.get().expect("built");
    let chosen = |app: &mut TestApp| app.update(|| selected.get_untracked());
    app.update(|| open.set(true));
    app.settle();
    app.tap_at(x, y);
    app.settle();
    assert_eq!(chosen(&mut app), 0, "held while its page shows");
    app.update(|| nav.push(|| column((text("Over it"),)).grow(1.0)));
    app.settle();
    app.tap_at(x, y);
    assert_eq!(chosen(&mut app), 1, "its page is covered");
}

// ---- one handle for one sidebar ----

#[test]
#[should_panic(expected = "a SidebarPane is for one sidebar")]
fn one_handle_for_two_sidebars_is_refused() {
    TestApp::from_config(window(600), || {
        |cx: &mut BuildCx| -> ElementId {
            let pane = own_pane(cx);
            let side = || sidebar("Gallery", signal(0_usize), pane, "Sidebar", text("Page"));
            column((side(), side())).build(cx)
        }
    });
}

#[test]
#[should_panic(expected = "a SidebarPane that no sidebar has")]
fn button_with_a_strange_handle_is_refused() {
    let mut app = TestApp::from_config(window(600), || {
        |cx: &mut BuildCx| -> ElementId {
            let (pane, other) = (own_pane(cx), own_pane(cx));
            let page = sidebar_button("Sidebar", other);
            sidebar("Gallery", signal(0_usize), pane, "Sidebar", page).build(cx)
        }
    });
    app.settle();
    app.tap(&toggle());
}

#[test]
fn rebuilt_sidebar_takes_its_handle_again() {
    let slot: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let keep = slot.clone();
    let mut app = TestApp::from_config(window(600), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let (pane, round) = (own_pane(cx), signal(0_u32));
            keep.set(Some(round));
            let root = cx.element();
            cx.bind_children(root, move |cx| {
                round.get();
                let page = sidebar_button("Sidebar", pane);
                vec![sidebar("Gallery", signal(0_usize), pane, "Sidebar", page).build(cx)]
            });
            root
        }
    });
    app.settle();
    let round = slot.get().expect("built");
    app.update(|| round.set(1));
    app.settle();
    tap(&mut app, &toggle());
    assert!(!app.shows(&pane()));
}

// ---- looks, sizes and settings ----

const HOVER: Rgba = Rgba(10, 200, 30, 255);
const HOVER_SHARE: f32 = 0.5;
const FILL_PRESSED: Rgba = Rgba(210, 21, 32, 255);
const FOCUS: Rgba = Rgba(116, 24, 236, 255);
const ROW_FOCUS: Rgba = Rgba(16, 224, 136, 255);
const CHROME: Rgba = Rgba(40, 41, 90, 255);
const ON_CHROME: Rgba = Rgba(240, 120, 10, 255);
const ON_CHROME_MUTED: Rgba = Rgba(0, 130, 140, 255);
const SELECTED: Rgba = Rgba(250, 240, 20, 255);
const ON_SELECTED: Rgba = Rgba(12, 14, 160, 255);
const SIDEBAR_ICON: Rgba = Rgba(20, 90, 250, 255);
const PANE: Rgba = Rgba(90, 30, 60, 255);
const CARD: Rgba = Rgba(230, 231, 232, 255);
const CARD_LINE: Rgba = Rgba(3, 200, 203, 255);
const LIFT_LINE: Rgba = Rgba(203, 4, 5, 255);
const RING_WIDTH: f32 = 3.0;
const CARD_SHADOW: ShadowStyle = ShadowStyle::new(5.0, 6.0, Rgba(7, 8, 9, 100));
const OVER_SHADOW: ShadowStyle = ShadowStyle::new(8.0, 20.0, Rgba(60, 5, 2, 120));

/// Every size of the sidebar apart from each other.
const STYLE: SidebarStyle = SidebarStyle::new(200.0, 31.0, 5.0, 9.0, 4.0, 7.0, 11.0)
    .with_pane_radius(13.0)
    .with_hover(ColorRole::Hover, HOVER_SHARE)
    .with_focus_role(ColorRole::TileOrange)
    .with_selected_lift();

/// The default look with every token the sidebar reads apart from the others.
fn marked(input: LookInput) -> Theme {
    let base = default_theme(input.dark);
    let colors = base
        .colors
        .with_role(ColorRole::Hover, HOVER)
        .with_role(ColorRole::FillPressed, FILL_PRESSED)
        .with_role(ColorRole::Focus, FOCUS)
        .with_role(ColorRole::Chrome, CHROME)
        .with_role(ColorRole::OnChrome, ON_CHROME)
        .with_role(ColorRole::OnChromeMuted, ON_CHROME_MUTED)
        .with_role(ColorRole::SidebarSelected, SELECTED)
        .with_role(ColorRole::OnSidebarSelected, ON_SELECTED)
        .with_role(ColorRole::SidebarIcon, SIDEBAR_ICON)
        .with_role(ColorRole::TileBlue, PANE)
        .with_role(ColorRole::TileOrange, ROW_FOCUS)
        .with_role(ColorRole::TileGreen, CARD)
        .with_role(ColorRole::Separator, CARD_LINE)
        .with_role(ColorRole::Outline, LIFT_LINE);
    let mut controls = base.controls.with_sidebar(STYLE);
    controls.focus_ring_width = RING_WIDTH;
    let solid = Material::Solid;
    let materials = crate::Materials::new(
        solid(ColorRole::Surface),
        solid(ColorRole::Surface),
        solid(ColorRole::Surface),
        solid(ColorRole::TileGreen),
    )
    .with_sidebar(solid(ColorRole::TileBlue));
    let raised = Level::new(1.0);
    Theme::new(colors, base.type_scale, base.space, base.radius)
        .with_controls(controls)
        .with_materials(materials)
        .with_levels(
            Levels::new(
                Level::new(40.0)
                    .with_line(2.0, ColorRole::Separator)
                    .with_shadow(CARD_SHADOW),
                raised,
                raised,
                raised.with_shadow(OVER_SHADOW),
            )
            .with_lift(
                Level::new(0.0)
                    .with_line(1.5, ColorRole::Outline)
                    .with_shadow(ShadowStyle::new(1.0, 2.0, Rgba(1, 1, 1, 200))),
            ),
        )
}

/// [`marked`] with a content panel that has no inset and no radius.
fn marked_flat(input: LookInput) -> Theme {
    let mut theme = marked(input);
    theme.controls.sidebar.content_inset = 0.0;
    theme.controls.sidebar.content_radius = 0.0;
    theme.colors.background = LIFT_LINE;
    theme
}

#[test]
fn pane_and_panel_follow_the_sidebar_style() {
    let mut f = fixture_in(Look::new(marked));
    let pane_quad = filled(&f.app, PANE);
    assert_eq!(pane_quad.len(), 1);
    let (inset, h) = (STYLE.pane_inset, HEIGHT as f32);
    assert_eq!(
        pane_quad[0].bounds,
        [inset, inset, STYLE.width, h - 2.0 * inset]
    );
    assert_eq!(pane_quad[0].radii, [STYLE.pane_radius; 4]);
    let selected = filled(&f.app, SELECTED);
    assert_eq!(selected[0].bounds[0], inset + STYLE.row_inset);
    assert_eq!(selected[0].bounds[2], STYLE.width - 2.0 * STYLE.row_inset);
    assert_eq!(selected[0].radii, [STYLE.row_radius; 4]);
    let [_, home, _, home_end] = bounds(&mut f.app, &row("Home"));
    let [_, list, ..] = bounds(&mut f.app, &row("List"));
    let target = f64::from(
        default_theme(false)
            .controls
            .min_target
            .max(STYLE.row_height),
    );
    assert_eq!(home_end - home, target, "at least the target");
    assert_eq!(home_end, list, "rows sit edge to edge");
    // The title is in the muted role; the label of a row that is not selected in its own.
    let muted = testing::instances(f.app.scene())
        .glyphs
        .iter()
        .filter(|g| g.color == premul(ON_CHROME_MUTED))
        .count();
    assert_eq!(muted, "Gallery".len());
    assert!(
        glyphs_in(&mut f.app, &row("List"))
            .iter()
            .all(|c| *c == premul(ON_CHROME))
    );
}

#[test]
fn panel_draws_the_card_level() {
    let f = fixture_in(Look::new(marked));
    let panel = filled(&f.app, CARD);
    assert_eq!(panel.len(), 1);
    assert_eq!(panel[0].radii, [STYLE.content_radius; 4], "its own radius");
    // The line is drawn over the page, so a page's own square box does not cut its corners.
    let line = rings(&f.app, CARD_LINE);
    assert_eq!(line.len(), 1);
    assert_eq!((line[0].border_width, line[0].radii), (2.0, panel[0].radii));
    assert_eq!(line[0].bounds, panel[0].bounds);
    assert_eq!(panel[0].border_width, 0.0, "and once");
    let shadows = testing::instances(f.app.scene()).shadows;
    let card: Vec<_> = shadows
        .iter()
        .filter(|s| s.color == premul(CARD_SHADOW.color))
        .collect();
    assert_eq!(card.len(), 1, "the panel's one shadow");
    assert_eq!(card[0].blur, 6.0);
    // The pane is flat.
    assert_eq!(filled(&f.app, PANE)[0].border_width, 0.0);
    assert_eq!(shadows.len(), 2, "the panel's and the selected row's");
}

#[test]
fn panel_line_is_no_node() {
    let mut f = fixture_in(Look::new(marked));
    let [x, y, w, h] = filled(&f.app, CARD)[0].bounds.map(f64::from);
    let tree = f.app.tree().clone();
    let boxes = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| n.bounds())
        .filter(|b| [b.x0, b.y0, b.x1, b.y1] == [x, y, x + w, y + h])
        .count();
    assert!(boxes <= 1, "the panel's own box, and none for the line");
}

#[test]
fn flat_panel_shows_the_page_background() {
    let mut f = fixture_in(Look::new(marked_flat));
    assert!(filled(&f.app, CARD).is_empty(), "no card under the page");
    assert!(rings(&f.app, CARD_LINE).is_empty(), "and no line over it");
    let page = filled(&f.app, LIFT_LINE);
    assert_eq!(page.len(), 1);
    assert_eq!(
        page[0].bounds,
        [0.0, 0.0, WIDTH as f32, HEIGHT as f32],
        "behind the inset pane too"
    );
    assert!(filled(&f.app, CHROME).is_empty());
    tap(&mut f.app, &toggle());
    assert_eq!(bounds(&mut f.app, &toggle())[0], 0.0, "from edge to edge");
}

#[test]
fn raised_panel_stands_on_the_chrome() {
    let f = fixture_in(Look::new(marked));
    let chrome = filled(&f.app, CHROME);
    assert_eq!(chrome.len(), 1);
    assert_eq!(chrome[0].bounds, [0.0, 0.0, WIDTH as f32, HEIGHT as f32]);
}

#[test]
fn selected_row_takes_the_lift_the_look_asks() {
    let f = fixture_in(Look::new(marked));
    let row = filled(&f.app, SELECTED);
    assert_eq!(row[0].border_width, 1.5);
    assert_eq!(row[0].border, premul(LIFT_LINE));
    let lifts = |f: &Fixture| {
        testing::instances(f.app.scene())
            .shadows
            .iter()
            .filter(|s| s.color == premul(Rgba(1, 1, 1, 200)))
            .count()
    };
    assert_eq!(lifts(&f), 1);
    fn plain(input: LookInput) -> Theme {
        let mut theme = marked(input);
        theme.controls.sidebar.selected_lift = false;
        theme
    }
    let f = fixture_in(Look::new(plain));
    assert_eq!(filled(&f.app, SELECTED)[0].border_width, 0.0);
    assert_eq!(lifts(&f), 0);
}

#[test]
fn default_look_sidebar_uses_its_role_values() {
    for dark in [false, true] {
        let mut f = fixture_in(crate::DEFAULT_LOOK);
        f.app.app_mut().set_system_dark(dark);
        f.app.settle();
        let c = crate::DEFAULT_LOOK
            .theme(input(dark, Density::Compact))
            .colors;
        let width = soft(dark).controls.sidebar.width;
        assert!(
            filled(&f.app, c.chrome)
                .iter()
                .any(|q| q.bounds[2] == width),
            "the pane, dark {dark}"
        );
        let [_, y0, ..] = bounds(&mut f.app, &row("Home"));
        assert!(
            filled(&f.app, c.sidebar_selected)
                .iter()
                .any(|q| q.bounds[1] == y0 as f32),
            "the selected row, dark {dark}"
        );
        assert!(glyphs_in(&mut f.app, &row("Home")).contains(&premul(c.on_sidebar_selected)));
        assert!(glyphs_in(&mut f.app, &row("List")).contains(&premul(c.on_chrome)));
    }
}

#[test]
fn soft_sidebar_matches_the_soft_column() {
    let grey = |v: u8, b: u8| Rgba(v, v, b, 255);
    for density in [Density::Touch, Density::Compact] {
        for (dark, want) in [
            (
                false,
                [
                    grey(244, 245),
                    grey(82, 91),
                    grey(82, 91),
                    grey(255, 255),
                    grey(24, 27),
                    grey(82, 91),
                ],
            ),
            (
                true,
                [
                    grey(9, 11),
                    grey(161, 170),
                    grey(161, 170),
                    grey(39, 42),
                    grey(250, 250),
                    grey(161, 170),
                ],
            ),
        ] {
            let t = SOFT.theme(input(dark, density));
            let roles = [
                ColorRole::Chrome,
                ColorRole::OnChrome,
                ColorRole::OnChromeMuted,
                ColorRole::SidebarSelected,
                ColorRole::OnSidebarSelected,
                ColorRole::SidebarIcon,
            ];
            assert_eq!(
                roles.map(|r| t.colors.get(r)),
                want,
                "dark {dark} {density:?}"
            );
            assert_eq!(
                t.materials.get(MaterialRole::Sidebar),
                Material::Solid(ColorRole::Chrome)
            );
            let s = t.controls.sidebar;
            assert_eq!(
                [
                    s.width,
                    s.row_height,
                    s.row_radius,
                    s.row_inset,
                    s.pane_inset,
                    s.content_inset,
                    s.content_radius,
                    s.pane_radius,
                ],
                [236.0, 30.0, 7.0, 8.0, 0.0, 6.0, 8.0, 0.0]
            );
            assert_eq!(s.hover, (ColorRole::FillPressed, 0.55));
            assert!(s.selected_lift);
            assert_eq!(s, crate::DEFAULT_SIDEBAR_STYLE);
        }
    }
}

#[test]
fn soft_hover_shows_on_the_chrome() {
    // `Hover` in Soft is the chrome's own colour in the light theme, so a row reads another role.
    for dark in [false, true] {
        let t = soft(dark);
        let (role, share) = t.controls.sidebar.hover;
        let lit = crate::hover::over(faded(t.colors.get(role), share), Some(t.colors.chrome));
        assert_ne!(lit, t.colors.chrome, "dark {dark}");
        assert_ne!(lit, t.colors.fill_pressed, "weaker than a press");
        for text in [t.colors.on_chrome, t.colors.on_chrome_muted] {
            let ratio = contrast(text, lit);
            assert!(ratio >= 4.5, "dark {dark}: {ratio:.2}");
        }
    }
}

#[test]
fn pane_draws_only_the_sidebar_material() {
    let f = fixture_in(Look::new(marked));
    let style = STYLE;
    let boxes: Vec<_> = quads(&f.app)
        .into_iter()
        .filter(|q| q.bounds[0] == style.pane_inset && q.bounds[2] == style.width)
        .collect();
    assert_eq!(boxes.len(), 1, "one box");
    assert_eq!(boxes[0].fill, premul(PANE));
    assert_eq!(boxes[0].border_width, 0.0);
}

const PANE_GLASS: GlassStyle = GlassStyle::new(Rgba(1, 2, 3, 40), Rgba(33, 66, 99, 255))
    .with_border(0.5, Rgba(0, 0, 0, 80))
    .with_model(PANE_MODEL, PANE_MODEL);
/// A blur of 22 dp and a lens of 12 dp.
const PANE_MODEL: GlassModel = GlassModel::IDENTITY
    .with_blur_dp(22.0)
    .with_lens((0.5, 24.0), (0.25, 12.0));
const GLASS: GlassTokens = GlassTokens::new(PANE_GLASS);

#[test]
fn glass_sidebar_material_draws_its_fallback() {
    fn glassy(input: LookInput) -> Theme {
        let t = marked(input);
        t.with_materials(t.materials.with_sidebar(Material::Glass(GLASS)))
    }
    let f = fixture_in(Look::new(glassy));
    let mut pane = boxes(&f.app);
    pane.retain(|b| b.fill == premul(PANE_GLASS.fallback));
    assert_eq!(pane.len(), 1);
    assert_eq!(pane[0].bounds[2], STYLE.width);
    assert_eq!(pane[0].border_width, 0.5);
    assert_eq!(pane[0].border, premul(PANE_GLASS.border.1));
}

#[test]
fn sidebar_roles_and_material_stand_alone() {
    let base = default_theme(false);
    for role in [
        ColorRole::Chrome,
        ColorRole::OnChrome,
        ColorRole::OnChromeMuted,
        ColorRole::SidebarSelected,
        ColorRole::OnSidebarSelected,
        ColorRole::SidebarIcon,
    ] {
        let one = base.colors.with_role(role, PANE);
        assert_eq!(one.get(role), PANE, "{role:?}");
        assert_eq!(one.with_role(role, base.colors.get(role)), base.colors);
    }
    let materials = crate::Materials::default();
    let chrome = Material::Solid(ColorRole::Chrome);
    assert_eq!(materials.get(MaterialRole::Sidebar), chrome);
    let other = materials.with_sidebar(Material::Glass(GLASS));
    assert_eq!(other.get(MaterialRole::Sidebar), Material::Glass(GLASS));
    assert_eq!(other.with_sidebar(chrome), materials, "no other role moved");
}

#[test]
fn new_role_pairs_meet_aa_contrast() {
    for look in [crate::DEFAULT_LOOK, SOFT] {
        for density in [Density::Touch, Density::Compact] {
            for dark in [false, true] {
                let c = look.theme(input(dark, density)).colors;
                for (name, text, under) in [
                    ("label", c.on_chrome, c.chrome),
                    ("title", c.on_chrome_muted, c.chrome),
                    ("selected", c.on_sidebar_selected, c.sidebar_selected),
                ] {
                    let ratio = contrast(text, under);
                    assert!(ratio >= 4.5, "{name}, dark {dark}: {ratio:.2}");
                }
            }
        }
    }
}

#[test]
fn selection_repaints_rows_without_rebuild() {
    let mut f = fixture();
    let before = f.app.counts();
    tap(&mut f.app, &row("Lab"));
    let [_, y0, ..] = bounds(&mut f.app, &row("Lab"));
    assert!(
        filled(&f.app, soft(false).colors.sidebar_selected)
            .iter()
            .any(|q| q.bounds[1] == y0 as f32),
        "the fill moved to Lab"
    );
    let now = f.app.counts();
    assert_eq!(
        (now.live_elements, now.live_reactive_nodes),
        (before.live_elements, before.live_reactive_nodes)
    );
    assert_eq!(f.builds.get(), 1);
}

fn row_height(f: &mut Fixture) -> f64 {
    let [_, y0, _, y1] = bounds(&mut f.app, &row("Home"));
    y1 - y0
}

#[test]
fn rows_follow_font_scale_without_rebuild() {
    let mut f = fixture();
    let before = f.app.counts().live_elements;
    assert_eq!(row_height(&mut f), 30.0);
    f.app.app_mut().set_font_scale(2.5);
    f.app.settle();
    let line = soft(false).type_scale.get(TypeRole::Label);
    let tall = f64::from(line.size * line.line_height * 2.5);
    assert!(row_height(&mut f) >= tall, "the row holds its label");
    assert_eq!((f.app.counts().live_elements, f.builds.get()), (before, 1));
}

#[test]
fn rows_follow_bold_text_without_rebuild() {
    let mut f = fixture();
    let (before, measured) = (f.app.counts().live_elements, f.app.counts().measure_calls);
    f.app.app_mut().set_font_weight_adjustment(300);
    f.app.settle();
    assert!(f.app.counts().measure_calls > measured, "measured bold");
    assert_eq!((f.app.counts().live_elements, f.builds.get()), (before, 1));
}

#[test]
fn dark_mode_repaints_without_rebuild() {
    let mut f = fixture();
    let before = f.app.counts().live_elements;
    f.app.app_mut().set_system_dark(true);
    f.app.settle();
    assert!(!filled(&f.app, soft(true).colors.chrome).is_empty());
    assert_eq!((f.app.counts().live_elements, f.builds.get()), (before, 1));
}

#[test]
fn rows_meet_each_density_target() {
    for density in [Density::Compact, Density::Touch] {
        let mut f = fixture_with(SOFT, density, 600);
        let target = SOFT.theme(input(false, density)).controls.min_target;
        let floor = if density == Density::Touch {
            44.0
        } else {
            24.0
        };
        assert!(target >= floor);
        assert!(row_height(&mut f) >= f64::from(target), "{density:?}");
    }
}

// ---- the rule ----

/// What the rule says in an app of `width` dp at `density`, and each value it took.
fn rule_at(width_px: u32, density: Density) -> (bool, Vec<bool>) {
    let slot: Rc<Cell<Option<Memo<bool>>>> = Rc::default();
    let seen: Rc<RefCell<Vec<bool>>> = Rc::default();
    let (keep, log) = (slot.clone(), seen.clone());
    let config = TestAppConfig {
        width_px,
        height_px: 800,
        scale: 2.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| -> ElementId {
            let fits = sidebar_fits(cx);
            keep.set(Some(fits));
            let log = log.clone();
            framebind_core::effect(move || log.borrow_mut().push(fits.get()));
            text("Page").build(cx)
        }
    });
    app.app_mut().set_density(density);
    app.settle();
    let fits = slot.get().expect("built");
    let now = app.update(|| fits.get());
    (now, seen.borrow().clone())
}

#[test]
fn sidebar_fits_needs_compact_and_width() {
    let edge = (MIN_WIDTH_WITH_SIDEBAR_DP * 2.0) as u32;
    assert_eq!(MIN_WIDTH_WITH_SIDEBAR_DP, 640.0);
    assert!(rule_at(edge, Density::Compact).0);
    assert!(!rule_at(edge - 1, Density::Compact).0, "one pixel short");
    assert!(
        !rule_at(2 * edge, Density::Touch).0,
        "a wide `Touch` window"
    );
}

#[test]
fn sidebar_fits_knows_the_width_before_layout() {
    // The rule reads the window's size, so it is settled when the host has said it: no frame and
    // no layout is needed.
    let slot: Rc<Cell<Option<Memo<bool>>>> = Rc::default();
    let keep = slot.clone();
    let mut app = framebind_core::App::new(super::painter(), move || {
        move |cx: &mut BuildCx| -> ElementId {
            keep.set(Some(sidebar_fits(cx)));
            text("Page").build(cx)
        }
    });
    let fits = slot.get().expect("built");
    assert!(!app.update(|| fits.get()), "no window so far");
    app.set_density(Density::Compact);
    app.set_viewport(1800, 1200, 2.0);
    assert!(app.update(|| fits.get()), "before the first frame");
}

// ---- rule 11 ----

#[test]
fn sidebar_at_rest_wants_no_frame() {
    let mut f = fixture();
    f.app.assert_steady();
    tap(&mut f.app, &toggle());
    f.app.assert_steady();
}

#[test]
fn move_inside_a_row_allocates_nothing() {
    let mut f = fixture();
    let (x, y) = f.app.node(&row("List")).middle_dp();
    f.app.hover(x, y);
    f.app.settle();
    for step in 1..=10_u8 {
        let (drawn, ops) = heap::count(|| {
            f.app.hover(x + f32::from(step), y);
            f.app.frame()
        });
        assert_eq!((drawn, ops), (false, 0), "move {step}");
    }
}

/// The heap operations of a whole hover fill, from the pointer's enter to the frame it rests in,
/// after one fill that came and went, and the frames it drew.
fn hover_ops(app: &mut TestApp, find: &Finder) -> (u64, u32) {
    let (x, y) = app.node(find).middle_dp();
    app.hover(x, y);
    app.settle();
    app.hover_end();
    app.settle();
    let mut frames = 0;
    let ((), ops) = heap::count(|| {
        app.hover(x, y);
        draw_to_rest(app, |_| frames += 1);
    });
    app.assert_steady();
    app.hover_end();
    app.settle();
    (ops, frames)
}

#[test]
fn row_hover_costs_what_button_hover_costs() {
    let mut f = fixture();
    let (button, button_frames) = hover_ops(&mut f.app, &Finder::label("Inside"));
    let (row, row_frames) = hover_ops(&mut f.app, &row("List"));
    // A fill costs no heap operation since a signal's set reuses its box (2026-12-18), so the
    // frames drawn show that each fill moved.
    assert!(button_frames > 0 && row_frames > 0, "both fills moved");
    assert_eq!(row, button);
}

/// The heap operations of a Tab from the page's first control to its second, and its frame, beside a
/// pane of `rows` rows.
fn page_tab_ops(rows: usize) -> u64 {
    let mut app = TestApp::from_config(window(600), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let pane = SidebarPane::new(cx, signal(true));
            let selected = signal(0_usize);
            let mut view = sidebar("Gallery", selected, pane, "Sidebar", page(pane));
            for i in 0..rows {
                view = view.row(format!("Row {i}"), |r| r);
            }
            view.build(cx)
        }
    });
    app.settle();
    let to_second = |app: &mut TestApp| {
        press(app, Key::Tab);
        app.frame();
    };
    // Once round first, which makes the room the later moves use again.
    for _ in 0..5 {
        to_second(&mut app);
    }
    let toggle = app.node(&toggle()).id;
    while focused(&mut app) != toggle {
        to_second(&mut app);
    }
    heap::count(|| to_second(&mut app)).1
}

#[test]
fn focus_on_the_page_runs_no_row() {
    // What one more row adds is core's own walk over one more stop. 5 and 6 rows fit the same room of
    // the walk's lists.
    assert_eq!(page_tab_ops(6) - page_tab_ops(5), 3);
}

/// The heap operations of a tap that opens a row and its frame: the tap, the write of the choice,
/// and the four bindings (fill, ring, label and semantics) of each of the two rows that change.
/// Found by running it once. It was 149 before the row's fill read one state, the choice with the
/// keyboard's focus, and before a row asked for the app's open dialogs, whose list the first tap makes
/// (2026-12-17), and 171 before effect and memo reruns kept their lists' room (2026-12-17).
const OPEN_OPS: u64 = 54;

#[test]
fn opening_a_row_costs_its_pinned_count() {
    let mut f = fixture();
    let (x, y) = f.app.node(&row("Text")).middle_dp();
    f.opened.borrow_mut().reserve(8);
    let (_, ops) = heap::count(|| {
        f.app.tap_at(x, y);
        f.app.frame()
    });
    assert_eq!(ops, OPEN_OPS, "the tap and the frame of the choice");
    f.app.settle();
    f.app.assert_steady();
}

#[test]
fn opening_reruns_two_rows_only() {
    // A row's label is read when its own bindings run: the row that loses the choice and the one
    // that gains it run theirs again, and no other.
    let reads: Rc<Vec<Cell<u32>>> = Rc::new((0..5).map(|_| Cell::new(0)).collect());
    let slot: Rc<Cell<Option<Signal<usize>>>> = Rc::default();
    let (counted, keep) = (reads.clone(), slot.clone());
    let mut app = TestApp::from_config(window(600), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let selected = signal(0_usize);
            keep.set(Some(selected));
            let pane = own_pane(cx);
            let mut view = sidebar("Gallery", selected, pane, "Sidebar", text("Page"));
            for i in 0..5 {
                let counted = counted.clone();
                view = view.row(
                    move || {
                        counted[i].set(counted[i].get() + 1);
                        format!("Row {i}")
                    },
                    |r| r,
                );
            }
            view.build(cx)
        }
    });
    app.settle();
    app.tree();
    let selected = slot.get().expect("built");
    let before: Vec<u32> = reads.iter().map(Cell::get).collect();
    app.update(|| selected.set(3));
    app.settle();
    app.tree();
    let reran: Vec<bool> = reads
        .iter()
        .zip(&before)
        .map(|(now, was)| now.get() > *was)
        .collect();
    assert_eq!(reran, [true, false, false, true, false]);
}

/// The heap operations of the key that hides the pane beside the content and its frame, of the key
/// that shows it, and of the same two by the button, whose press adds 10. The write of the app's
/// signal runs the pane's place, which its bindings read, and the frame lays the content out at its
/// new width. Found by running them once; 86 and 116 before a narrow window had a place of its own
/// for the pane (2026-12-17), 107 and 137 before effect and memo reruns kept their lists' room
/// (2026-12-17).
const KEY_OPS: [u64; 2] = [68, 68];
const BUTTON_OPS: [u64; 2] = [78, 78];

#[test]
fn toggling_costs_its_pinned_count() {
    let mut f = fixture();
    // Once there and back by each way: the first pass makes the room every later one uses again.
    for _ in 0..2 {
        hide_by_key(&mut f.app);
        f.app.settle();
        tap(&mut f.app, &toggle());
    }
    let by_key = [(); 2].map(|()| {
        let (_, ops) = heap::count(|| {
            hide_by_key(&mut f.app);
            f.app.frame()
        });
        f.app.settle();
        ops
    });
    assert_eq!(by_key, KEY_OPS, "the key");
    let by_button = [(); 2].map(|()| {
        let (x, y) = f.app.node(&toggle()).middle_dp();
        let (_, ops) = heap::count(|| {
            f.app.tap_at(x, y);
            f.app.frame()
        });
        f.app.settle();
        ops
    });
    assert_eq!(by_button, BUTTON_OPS, "the button");
    f.app.assert_steady();
}
