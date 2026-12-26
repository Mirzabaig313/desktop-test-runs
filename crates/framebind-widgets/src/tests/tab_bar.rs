//! The bottom tab bar: its tree, taps and keys, the bottom edge it keeps clear, the shape each
//! look gives it, the hiding the app asks for, and rule 11 on a choice and on hide and show.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::Role;
use framebind_core::testing;
use framebind_core::{
    BuildCx, Density, Edges, ElementId, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase,
    Signal, View, signal,
};
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::premul;
use crate::soft::soft_theme;
use crate::{
    ColorRole, Look, LookInput, MAX_TABS, TabBarStyle, Theme, button, column, default_theme, icon,
    icons, set_look, spacer, tab_bar,
};

const NAMES: [&str; 4] = ["Home", "Pages", "Fields", "Lab"];
const ICONS: [framebind_core::IconData; 4] = [
    icons::HOUSE,
    icons::LAYOUT_GRID,
    icons::TEXT_CURSOR_INPUT,
    icons::FLASK_CONICAL,
];

type Opened = Rc<RefCell<Vec<usize>>>;

/// The app of a column that holds a button, a spacer and the bar of four tabs at the bottom of a
/// 400 x 800 dp phone, and what the tests drive it with.
struct Fixture {
    app: TestApp,
    selected: Signal<usize>,
    hide: Signal<bool>,
    opened: Opened,
    builds: Rc<Cell<u32>>,
}

type Signals = (Signal<usize>, Signal<bool>);

fn config(safe_bottom: f32) -> TestAppConfig {
    TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        safe_area: Edges {
            bottom: safe_bottom,
            ..Edges::default()
        },
        ..TestAppConfig::default()
    }
}

fn fixture_with(safe_bottom: f32, with_hidden: bool, tabs: usize) -> Fixture {
    let opened = Opened::default();
    let builds = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signals>>> = Rc::new(Cell::new(None));
    let (log, count, keep) = (opened.clone(), builds.clone(), slot.clone());
    let mut app = TestApp::from_config(config(safe_bottom), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let (selected, hide) = (signal(0_usize), signal(false));
            keep.set(Some((selected, hide)));
            count.set(count.get() + 1);
            let log = log.clone();
            let mut bar = tab_bar(selected).on_open(move |i| log.borrow_mut().push(i));
            for i in 0..tabs {
                let name = NAMES.get(i).copied().unwrap_or("More");
                bar = bar.tab(name, move |t| t.icon(ICONS[i % ICONS.len()]));
            }
            if with_hidden {
                bar = bar.hidden(move || hide.get());
            }
            column((button("Top").on_tap(|| {}), spacer(), bar)).build(cx)
        }
    });
    app.settle();
    let (selected, hide) = slot.get().expect("built");
    Fixture {
        app,
        selected,
        hide,
        opened,
        builds,
    }
}

fn fixture() -> Fixture {
    fixture_with(0.0, false, 4)
}

fn tab(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Tab)
}

fn key(app: &mut TestApp, key: Key) -> bool {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()))
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

fn key_with(app: &mut TestApp, key: Key, modifiers: Modifiers) -> bool {
    app.app_mut().key_event(KeyEvent::new(key, modifiers))
}

fn bounds(app: &mut TestApp, finder: &Finder) -> (f64, f64, f64, f64) {
    let b = app.node(finder).bounds_dp;
    (b.x0, b.y0, b.x1, b.y1)
}

// ---- the tree, taps and keys ----

#[test]
fn tabs_carry_selection_position_and_count() {
    let mut f = fixture();
    let list = f.app.node(&Finder::label("Tabs").and_role(Role::TabList));
    let tree = f.app.tree().clone();
    let in_tree = |id| {
        &tree
            .nodes
            .iter()
            .find(|(i, _)| *i == id)
            .expect("in tree")
            .1
    };
    assert_eq!(
        in_tree(list.id).size_of_set(),
        Some(4),
        "the list holds the count"
    );
    for (i, name) in NAMES.iter().enumerate() {
        let node = f.app.node(&tab(name));
        let (_, n) = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == node.id)
            .expect("in tree");
        assert_eq!(n.is_selected(), Some(i == 0), "{name}");
        assert_eq!(n.position_in_set(), Some(i), "{name}");
        assert_eq!(n.size_of_set(), None, "{name}: the list holds the count");
    }
    assert_eq!(f.app.nodes(&Finder::role(Role::Tab)).len(), 4, "four tabs");
    assert_eq!(f.app.nodes(&Finder::role(Role::Button)).len(), 1, "Top");
}

#[test]
fn the_tab_list_holds_only_the_tabs() {
    // The label, the icon and the separator line are drawn parts: a screen reader reads each tab
    // once, as a tab, and finds no text or image under it.
    let mut f = fixture();
    let group = f.app.node(&Finder::label("Tabs")).id;
    let tree = f.app.tree().clone();
    let node = |id| {
        &tree
            .nodes
            .iter()
            .find(|(i, _)| *i == id)
            .expect("in tree")
            .1
    };
    let mut below = vec![group];
    let mut roles = Vec::new();
    while let Some(id) = below.pop() {
        roles.push(node(id).role());
        below.extend(node(id).children());
    }
    let tabs = roles.iter().filter(|r| **r == Role::Tab).count();
    assert_eq!(tabs, 4, "four tabs");
    // The list, then per tab its tab and the container of its pill, and one more container of
    // the row: no node for the icon, the label or the line.
    assert_eq!(roles.len(), 10, "{roles:?}");
    let drawn: Vec<_> = roles
        .iter()
        .filter(|r| !matches!(r, Role::Tab | Role::TabList | Role::GenericContainer))
        .collect();
    assert!(drawn.is_empty(), "parts a reader would stop on: {drawn:?}");
}

#[test]
fn tabs_open_by_tap_enter_and_space() {
    let mut f = fixture();
    f.app.tap(&tab("Pages"));
    assert_eq!(*f.opened.borrow(), [1], "a tap");
    let selected = f.selected;
    assert_eq!(
        f.app.update(|| selected.get_untracked()),
        1,
        "writes the choice"
    );
    f.app.accessibility_click(&tab("Lab"));
    assert_eq!(*f.opened.borrow(), [1, 3], "a screen reader's click");
    f.app.tap(&tab("Lab"));
    assert_eq!(*f.opened.borrow(), [1, 3, 3], "the chosen tab reports too");
    // Tab enters the bar at the chosen tab (Lab); Left moves to Fields; Enter and Space choose.
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::Left));
    assert!(key(&mut f.app, Key::Enter));
    f.app.frame();
    assert_eq!(f.opened.borrow().last(), Some(&2), "Enter");
    assert!(key(&mut f.app, Key::Left));
    assert!(key(&mut f.app, Key::Char(' ')));
    f.app.frame();
    assert_eq!(f.opened.borrow().last(), Some(&1), "Space");
}

#[test]
fn tabs_are_one_stop_entered_at_the_choice() {
    let mut f = fixture();
    let selected = f.selected;
    f.app.update(|| selected.set(2));
    f.app.frame();
    let top = f.app.node(&Finder::label("Top").and_role(Role::Button)).id;
    let [home, pages, fields, lab] = NAMES.map(|n| f.app.node(&tab(n)).id);
    let at = |app: &mut TestApp| app.app_mut().accessibility_tree().focus;
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(at(&mut f.app), top);
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(at(&mut f.app), fields, "Tab enters at the chosen tab");
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(at(&mut f.app), top, "and leaves in one step");
    assert!(key_with(&mut f.app, Key::Tab, shift()));
    assert_eq!(
        at(&mut f.app),
        fields,
        "Shift+Tab enters at the chosen tab too"
    );
    for expected in [pages, home] {
        assert!(key(&mut f.app, Key::Left));
        assert_eq!(at(&mut f.app), expected);
    }
    assert!(!key(&mut f.app, Key::Left), "the arrows stop at the first");
    for expected in [pages, fields, lab] {
        assert!(key(&mut f.app, Key::Right));
        assert_eq!(at(&mut f.app), expected);
    }
    assert!(!key(&mut f.app, Key::Right), "and at the last");
}

#[test]
fn more_tabs_than_the_limit_are_cut() {
    let mut f = fixture_with(0.0, false, MAX_TABS + 2);
    assert_eq!(f.app.nodes(&Finder::role(Role::Tab)).len(), MAX_TABS);
}

#[test]
fn the_bar_label_names_the_group() {
    let mut app = TestApp::from_config(config(0.0), || {
        let selected = signal(0_usize);
        column((tab_bar(selected)
            .label("Main tabs")
            .tab("Home", |t| t.icon(icons::HOUSE)),))
    });
    app.settle();
    assert!(app.shows(&Finder::label("Main tabs")));
    assert!(!app.shows(&Finder::label("Tabs")));
}

// ---- the shape ----

#[test]
fn soft_bar_sits_on_the_gesture_inset() {
    let mut f = fixture_with(34.0, false, 4);
    let (_, y0, _, y1) = bounds(&mut f.app, &Finder::label("Tabs"));
    assert_eq!(y1, 800.0, "the bar draws to the edge");
    assert_eq!(y1 - y0, 80.0 + 34.0, "its 80 dp and the inset");
    let (_, _, _, home_bottom) = bounds(&mut f.app, &tab("Home"));
    assert!(
        home_bottom <= 800.0 - 34.0,
        "the tabs sit above the gesture inset"
    );
}

#[test]
fn soft_bar_is_attached_with_a_top_line() {
    // The dark theme: a white bar over a white window leaves no quad of its own in the light one.
    let mut f = fixture();
    f.app.app_mut().set_system_dark(true);
    f.app.settle();
    let c = default_theme(true).colors;
    let (x0, y0, x1, y1) = bounds(&mut f.app, &Finder::label("Tabs"));
    assert_eq!((x0, x1, y1 - y0), (0.0, 400.0, 80.0));
    let quads = testing::instances(f.app.scene()).quads;
    let bar = quads
        .iter()
        .find(|q| q.bounds[2] == 400.0 && q.bounds[3] == 80.0)
        .expect("the bar");
    assert_eq!(bar.fill, premul(c.surface));
    assert_eq!(bar.radii, [0.0; 4]);
    let line = quads
        .iter()
        .find(|q| q.bounds[3] == 1.0 && q.bounds[2] == 400.0)
        .expect("the top line");
    assert_eq!(line.fill, premul(c.separator));
    assert_eq!(line.bounds[1], y0 as f32, "on top");
}

fn floating(input: LookInput) -> Theme {
    let t = soft_theme(input);
    let style = TabBarStyle::new(62.0, 0.0, 0.0, 54.0, 22.0, 26.0, 21.0)
        .with_pill_role(ColorRole::Fill)
        .with_label_in_pill()
        .with_label(10.0, 600);
    t.with_controls(t.controls.with_tab_bar(style))
}

#[test]
fn glass_bar_floats_with_its_insets() {
    let mut f = fixture_with(0.0, false, 4);
    f.app.app_mut().set_system_dark(true);
    f.app.update(|| set_look(Look::new(floating)));
    f.app.settle();
    let (x0, y0, x1, y1) = bounds(&mut f.app, &Finder::label("Tabs"));
    assert_eq!((x0, x1), (21.0, 379.0), "21 dp from the sides");
    assert!(
        (y1 - (800.0 - 26.0)).abs() < 0.01,
        "26 dp above the bottom: {y1}"
    );
    assert_eq!(y1 - y0, 62.0, "62 dp tall");
    let bar = testing::instances(f.app.scene())
        .quads
        .into_iter()
        .find(|q| q.bounds[2] == 358.0)
        .expect("the capsule");
    assert_eq!(bar.radii, [999.0; 4]);
    // The home indicator's inset wins over 26 dp where it is larger.
    let mut tall = fixture_with(40.0, false, 4);
    tall.app.update(|| set_look(Look::new(floating)));
    tall.app.settle();
    let (_, _, _, bottom) = bounds(&mut tall.app, &Finder::label("Tabs"));
    assert!((bottom - (800.0 - 40.0)).abs() < 0.01, "{bottom}");
}

/// In a wide window the floating bar hugs its tabs, centred, instead of spanning the window.
#[test]
fn a_floating_bar_hugs_its_tabs_when_wide() {
    for hideable in [false, true] {
        let mut f = fixture_with(0.0, hideable, 4);
        f.app.update(|| set_look(Look::new(floating)));
        f.app.app_mut().set_viewport(1_000, 800, 1.0);
        f.app.settle();
        let (x0, _, x1, _) = bounds(&mut f.app, &Finder::label("Tabs"));
        assert_eq!((x0, x1), (320.0, 680.0), "90 dp a tab, centred");
    }
}

/// A large text size widens each tab so its label has room, within the cap and the window; a
/// small one keeps the 90 dp a tab.
#[test]
fn a_floating_bar_grows_with_the_text_size() {
    let mut f = fixture_with(0.0, true, 4);
    f.app.update(|| set_look(Look::new(floating)));
    f.app.app_mut().set_viewport(1_000, 800, 1.0);
    f.app.app_mut().set_font_scale(0.85);
    f.app.settle();
    let (x0, _, x1, _) = bounds(&mut f.app, &Finder::label("Tabs"));
    assert_eq!((x0, x1), (320.0, 680.0), "no narrower below a scale of 1");
    f.app.app_mut().set_font_scale(1.25);
    f.app.settle();
    let (x0, _, x1, _) = bounds(&mut f.app, &Finder::label("Tabs"));
    assert_eq!((x0, x1), (275.0, 725.0), "112.5 dp a tab, centred");
    f.app.app_mut().set_font_scale(2.0);
    f.app.settle();
    let (x0, _, x1, _) = bounds(&mut f.app, &Finder::label("Tabs"));
    assert_eq!((x0, x1), (260.0, 740.0), "within the 480 dp cap");
    f.app.app_mut().set_viewport(400, 800, 1.0);
    f.app.settle();
    let (x0, _, x1, _) = bounds(&mut f.app, &Finder::label("Tabs"));
    assert_eq!(
        (x0, x1),
        (21.0, 379.0),
        "within the window less the margins"
    );
}

#[test]
fn a_hideable_bar_keeps_its_shape_when_shown() {
    // The slot that holds the bar must not narrow or shrink it: the app's pages always pass
    // `hidden`, and every other shape test builds the bar without it.
    let mut soft = fixture_with(34.0, true, 4);
    let (x0, y0, x1, y1) = bounds(&mut soft.app, &Finder::label("Tabs"));
    assert_eq!((x0, x1, y1), (0.0, 400.0, 800.0), "attached, full width");
    assert_eq!(y1 - y0, 80.0 + 34.0);
    let mut glass = fixture_with(0.0, true, 4);
    glass.app.update(|| set_look(Look::new(floating)));
    glass.app.settle();
    let (x0, y0, x1, y1) = bounds(&mut glass.app, &Finder::label("Tabs"));
    assert_eq!((x0, x1), (21.0, 379.0), "21 dp from the sides");
    assert!((y1 - (800.0 - 26.0)).abs() < 0.01, "26 dp above the bottom");
    assert_eq!(y1 - y0, 62.0);
}

#[test]
fn compact_bar_keeps_the_touch_sizes() {
    let mut f = fixture();
    f.app.app_mut().set_density(Density::Compact);
    f.app.settle();
    let (_, y0, _, y1) = bounds(&mut f.app, &Finder::label("Tabs"));
    assert_eq!(y1 - y0, 80.0, "a narrow Compact window shows the same bar");
}

#[test]
fn tabs_meet_the_touch_target_at_both_densities() {
    for density in [Density::Touch, Density::Compact] {
        let mut f = fixture();
        f.app.app_mut().set_density(density);
        f.app.settle();
        let min = f64::from(default_theme(false).controls.min_target);
        for name in NAMES {
            let (x0, y0, x1, y1) = bounds(&mut f.app, &tab(name));
            assert!(
                x1 - x0 >= min && y1 - y0 >= min,
                "{name} at {density:?}: {} x {} against {min}",
                x1 - x0,
                y1 - y0
            );
        }
    }
}

/// The glyph colours of the icons of the last frame, in tree order, and of a reference icon.
fn glyph_colors(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect()
}

fn icon_color(role: ColorRole, dark: bool) -> [f32; 4] {
    let mut reference = TestApp::from_config(config(0.0), move || {
        column((icon(icons::HOUSE).size(22.0).color(role),))
    });
    reference.app_mut().set_system_dark(dark);
    reference.settle();
    glyph_colors(&reference)[0]
}

#[test]
fn selected_tab_draws_the_pill_and_accent() {
    for dark in [false, true] {
        let mut f = fixture();
        f.app.app_mut().set_system_dark(dark);
        f.app.settle();
        let c = default_theme(dark).colors;
        let (x0, y0, x1, y1) = bounds(&mut f.app, &tab("Home"));
        let quads = testing::instances(f.app.scene()).quads;
        let pill = quads
            .iter()
            .find(|q| q.bounds[2] == 56.0 && q.bounds[3] == 30.0)
            .expect("the pill");
        assert_eq!(pill.fill, premul(c.accent_tint), "dark {dark}");
        assert_eq!(pill.radii, [15.0; 4]);
        assert!(pill.bounds[1] >= y0 as f32 && pill.bounds[0] > x0 as f32);
        assert!(x1 > x0 && y1 > y0);
        assert_eq!(
            quads
                .iter()
                .filter(|q| q.bounds[2] == 56.0 && q.bounds[3] == 30.0)
                .count(),
            1,
            "one pill, on the chosen tab"
        );
        // The chosen icon is `Primary`, the others `OnSurfaceMuted`.
        let colors = glyph_colors(&f.app);
        let (chosen, rest) = (
            icon_color(ColorRole::Primary, dark),
            icon_color(ColorRole::OnSurfaceMuted, dark),
        );
        assert!(colors.contains(&chosen), "dark {dark}: the accent icon");
        assert!(
            colors.iter().filter(|c| **c == rest).count() >= 3,
            "dark {dark}: the other icons rest"
        );
    }
}

#[test]
fn pressed_tab_draws_the_strong_tint() {
    let mut f = fixture();
    let (x0, y0, x1, y1) = bounds(&mut f.app, &tab("Pages"));
    let (x, y) = (((x0 + x1) / 2.0) as f32, ((y0 + y1) / 2.0) as f32);
    let now = f.app.now_ns();
    f.app
        .app_mut()
        .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, now));
    f.app.frame();
    let want = premul(default_theme(false).colors.accent_tint_strong);
    let quads = testing::instances(f.app.scene()).quads;
    assert!(
        quads
            .iter()
            .any(|q| q.bounds[2] == 56.0 && q.bounds[3] == 30.0 && q.fill == want),
        "the pressed tab's pill"
    );
}

// ---- hiding ----

#[test]
fn hidden_bar_takes_no_room_and_no_touch() {
    let mut f = fixture_with(0.0, true, 4);
    assert!(f.app.shows(&tab("Pages")));
    let hide = f.hide;
    f.app.update(|| hide.set(true));
    f.app.settle();
    assert!(!f.app.shows(&Finder::label("Tabs")), "not in the tree");
    assert!(!f.app.shows(&tab("Pages")));
    let (_, _, _, top_bottom) = bounds(&mut f.app, &Finder::label("Top"));
    assert!(top_bottom < 100.0);
    // A tap where a tab was reaches nothing.
    f.app.tap_at(130.0, 770.0);
    assert!(
        f.opened.borrow().is_empty(),
        "no touch reaches a hidden bar"
    );
    assert!(key(&mut f.app, Key::Tab), "Top");
    assert!(!key(&mut f.app, Key::Tab), "no tab to move to");
    f.app.update(|| hide.set(false));
    f.app.settle();
    let (_, y0, _, y1) = bounds(&mut f.app, &Finder::label("Tabs"));
    assert_eq!((y0, y1), (720.0, 800.0), "back at the bottom");
    f.app.tap(&tab("Pages"));
    assert_eq!(*f.opened.borrow(), [1]);
    assert_eq!(f.builds.get(), 1, "the app's tree was not rebuilt");
}

#[test]
fn hidden_bar_adds_no_gap_to_a_column() {
    // A box with no size still takes a gap in a column that has one: the hidden bar must not.
    let hide = Rc::new(Cell::new(None::<Signal<bool>>));
    let keep = hide.clone();
    let mut app = TestApp::from_config(config(0.0), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let (selected, hidden) = (signal(0_usize), signal(false));
            keep.set(Some(hidden));
            let bar = tab_bar(selected)
                .tab("Home", |t| t.icon(icons::HOUSE))
                .hidden(move || hidden.get());
            column((spacer(), button("Bottom").on_tap(|| {}), bar))
                .gap(20.0)
                .build(cx)
        }
    });
    app.settle();
    let hidden = hide.get().expect("built");
    let (_, _, _, shown_bottom) = bounds(&mut app, &Finder::label("Bottom"));
    assert_eq!(
        shown_bottom, 700.0,
        "the 80 dp bar and the gap are under it"
    );
    app.update(|| hidden.set(true));
    app.settle();
    let (_, _, _, bottom) = bounds(&mut app, &Finder::label("Bottom"));
    assert_eq!(bottom, 800.0, "the button takes the bar's place, no gap");
}

#[test]
fn shown_again_a_bar_keeps_its_choice() {
    let mut f = fixture_with(0.0, true, 4);
    f.app.tap(&tab("Fields"));
    let hide = f.hide;
    f.app.update(|| hide.set(true));
    f.app.settle();
    f.app.update(|| hide.set(false));
    f.app.settle();
    let tree = f.app.tree().clone();
    let id = f.app.node(&tab("Fields")).id;
    let (_, n) = tree.nodes.iter().find(|(i, _)| *i == id).expect("in tree");
    assert_eq!(
        n.is_selected(),
        Some(true),
        "the choice is the app's signal"
    );
}

// ---- rule 11 ----

#[test]
fn tab_bar_at_rest_wants_no_frame() {
    let mut f = fixture();
    f.app.assert_at_rest();
    f.app.assert_steady();
    let mut hidden = fixture_with(0.0, true, 4);
    hidden.app.assert_at_rest();
    hidden.app.assert_steady();
    let hide = hidden.hide;
    hidden.app.update(|| hide.set(true));
    hidden.app.settle();
    hidden.app.assert_steady();
}

/// The heap operations of a tap that chooses a tab and the frame after it, of the write that hides
/// the bar and its frame, and of the write that shows it again and its frame. The event reruns the
/// bindings that read the choice, so it is counted with the frame. Found by running them once.
/// `SHOW_OPS` was 715 on rustybuzz 0.20.1: 8 layouts, each 10 operations fewer on harfrust with
/// the Latin fixture font (2026-12-12); the other two lay out nothing and did not move.
/// `HIDE_OPS` was 419 and `SHOW_OPS` 635 before each of the 4 tabs held its hover strength and
/// handler, and `CHOICE_OPS` 158 (2026-12-16): a tab that is not chosen reads its strength. It was
/// 159 before a tab asked for the app's open dialogs (2026-12-17), whose list the first tap makes.
/// The three were 160, 430 and 646 before effect and memo reruns kept their lists' room
/// (2026-12-17).
const CHOICE_OPS: u64 = 37;
const HIDE_OPS: u64 = 403;
const SHOW_OPS: u64 = 619;

#[test]
fn choosing_a_tab_costs_its_pinned_count() {
    let mut f = fixture();
    let (x0, y0, x1, y1) = bounds(&mut f.app, &tab("Pages"));
    let (x, y) = (((x0 + x1) / 2.0) as f32, ((y0 + y1) / 2.0) as f32);
    let (_, ops) = heap::count(|| {
        f.app.tap_at(x, y);
        f.app.frame()
    });
    assert_eq!(ops, CHOICE_OPS, "the tap and the frame of the choice");
    f.app.settle();
    f.app.assert_steady();
}

#[test]
fn choosing_reruns_two_tabs_only() {
    // Each tab's label is read when its own bindings run; only the tab that loses the choice and
    // the one that gains it run them again.
    let reads: Rc<Vec<Cell<u32>>> = Rc::new((0..5).map(|_| Cell::new(0)).collect());
    let keep: Rc<Cell<Option<Signal<usize>>>> = Rc::new(Cell::new(None));
    let (counted, slot) = (reads.clone(), keep.clone());
    let mut app = TestApp::from_config(config(0.0), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let selected = signal(0_usize);
            slot.set(Some(selected));
            let mut bar = tab_bar(selected);
            for i in 0..5 {
                let counted = counted.clone();
                bar = bar.tab(
                    move || {
                        counted[i].set(counted[i].get() + 1);
                        format!("Tab {i}")
                    },
                    |t| t.icon(icons::HOUSE),
                );
            }
            column((bar,)).build(cx)
        }
    });
    app.settle();
    app.tree();
    let selected = keep.get().expect("built");
    let before: Vec<u32> = reads.iter().map(Cell::get).collect();
    app.update(|| selected.set(1));
    app.settle();
    app.tree();
    let reran: Vec<bool> = reads
        .iter()
        .zip(&before)
        .map(|(now, was)| now.get() > *was)
        .collect();
    assert_eq!(reran, [true, true, false, false, false]);
}

#[test]
fn hiding_and_showing_cost_their_pinned_counts() {
    let mut f = fixture_with(0.0, true, 4);
    let hide = f.hide;
    let (_, hidden) = heap::count(|| {
        f.app.update(|| hide.set(true));
        f.app.frame()
    });
    assert_eq!(
        hidden, HIDE_OPS,
        "the write that hides the bar and its frame"
    );
    f.app.settle();
    let (_, shown) = heap::count(|| {
        f.app.update(|| hide.set(false));
        f.app.frame()
    });
    assert_eq!(shown, SHOW_OPS, "the write that shows it and its frame");
    f.app.settle();
    f.app.assert_steady();
}

// ---- the look ----

#[test]
fn labels_follow_font_scale_without_rebuild() {
    let mut f = fixture();
    let height = |f: &mut Fixture| {
        let b = f.app.node(&Finder::label("Tabs")).bounds_dp;
        b.y1 - b.y0
    };
    let (counts, builds, plain) = (f.app.counts(), f.builds.get(), height(&mut f));
    f.app.app_mut().set_font_scale(3.0);
    f.app.settle();
    assert!(height(&mut f) > plain, "the bar grows with its labels");
    f.app.app_mut().set_font_weight_adjustment(300);
    f.app.settle();
    let now = f.app.counts();
    assert_eq!(now.live_elements, counts.live_elements);
    assert_eq!(now.live_reactive_nodes, counts.live_reactive_nodes);
    assert_eq!(f.builds.get(), builds);
}

#[test]
fn labels_are_not_cut_at_a_large_font_scale() {
    // A tab is as wide as its label needs, never narrower than the look's item width: at three
    // times the size every letter is still drawn, where a fixed width left a letter and an ellipsis.
    let letters = |scale: f32| {
        let mut f = fixture();
        f.app.app_mut().set_font_scale(scale);
        f.app.settle();
        let tabs: Vec<_> = NAMES.iter().map(|n| bounds(&mut f.app, &tab(n))).collect();
        for (x0, _, x1, _) in &tabs {
            assert!(*x0 >= 0.0 && *x1 <= 400.0, "inside the bar: {tabs:?}");
        }
        testing::instances(f.app.scene()).glyphs.len()
    };
    assert_eq!(letters(3.0), letters(1.0), "no label is shortened");
}

#[test]
fn dark_mode_repaints_the_bar_without_rebuild() {
    let mut f = fixture();
    let (counts, before) = (f.app.counts(), glyph_colors(&f.app));
    f.app.app_mut().set_system_dark(true);
    f.app.settle();
    assert_ne!(before, glyph_colors(&f.app), "the colours change");
    let now = f.app.counts();
    assert_eq!(now.live_elements, counts.live_elements);
    assert_eq!(now.live_reactive_nodes, counts.live_reactive_nodes);
}

#[test]
fn tabs_wait_while_a_dialog_shows() {
    let slot: Rc<Cell<Option<Signals>>> = Rc::default();
    let keep = slot.clone();
    let mut app = TestApp::from_config(config(0.0), move || {
        let (open, selected) = (signal(false), signal(0_usize));
        keep.set(Some((selected, open)));
        let page = crate::dialog(open, "Sure?", crate::text("It goes"));
        let mut bar = tab_bar(selected);
        for name in NAMES {
            bar = bar.tab(name, |t| t);
        }
        crate::column((crate::column((page,)).grow(1.0), bar)).grow(1.0)
    });
    app.settle();
    let (x, y) = app.node(&tab("Fields")).middle_dp();
    let (selected, open) = slot.get().expect("built");
    let chosen = |app: &mut TestApp| app.update(|| selected.get_untracked());
    app.update(|| open.set(true));
    // Before a frame paints the dialog a tap is aimed at the bar; after it, at the scrim.
    app.tap_at(x, y);
    app.settle();
    assert_eq!(chosen(&mut app), 0, "the page under the dialog stays");
    app.tap_at(x, y);
    app.settle();
    assert_eq!(chosen(&mut app), 0, "the scrim covers the bar");
    assert!(
        !app.update(|| open.get_untracked()),
        "and closes the dialog"
    );
    app.update(|| open.set(false));
    app.settle();
    app.tap_at(x, y);
    assert_eq!(chosen(&mut app), 2);
}

#[test]
fn tab_bar_inside_a_dialog_works() {
    let slot: Rc<Cell<Option<Signal<usize>>>> = Rc::default();
    let keep = slot.clone();
    let mut app = TestApp::from_config(config(0.0), move || {
        let selected = signal(0_usize);
        keep.set(Some(selected));
        let mut bar = tab_bar(selected);
        for name in NAMES {
            bar = bar.tab(name, |t| t);
        }
        crate::column((crate::dialog(signal(true), "Settings", bar),)).grow(1.0)
    });
    app.settle();
    app.tap(&tab("Fields"));
    let selected = slot.get().expect("built");
    assert_eq!(app.update(|| selected.get_untracked()), 2);
}
