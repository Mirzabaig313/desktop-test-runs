//! The grouped list: a section's tree and drawing, a row's accessibility, taps and keys, the
//! row height function, and rule 11 at rest and on a press and a change of selection.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Action, Node, Role};
use framebind_core::testing;
use framebind_core::{
    BuildCx, Density, ElementId, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase, Signal,
    View, memo, signal,
};
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::{premul, quads};
use crate::{
    ColorRole, DEFAULT_LOOK, ListRow, LookInput, Theme, column, default_theme, icons, list_row,
    list_row_height, list_section, switch_row, virtual_list,
};

const SCALE: f32 = 2.0;
const MARGIN: f32 = 16.0;

/// The choice and the enabled flag of the fixture.
type Signals = (Signal<usize>, Signal<bool>);

/// The state, the counters and the build count of the fixture.
struct Fixture {
    app: TestApp,
    chosen: Signal<usize>,
    enabled: Signal<bool>,
    taps: Rc<RefCell<Vec<usize>>>,
    builds: Rc<Cell<u32>>,
    evals: Rc<[Cell<u32>; 4]>,
}

fn config() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 1600,
        scale: SCALE,
        ..TestAppConfig::default()
    }
}

/// A section "Pages" of four rows: List and Fields with a tile, a subtitle and a chevron (List with
/// a value), About with nothing to tap, and Notes, plain, that can be switched off.
fn fixture() -> Fixture {
    let taps = Rc::new(RefCell::new(Vec::new()));
    let builds = Rc::new(Cell::new(0));
    let evals: Rc<[Cell<u32>; 4]> = Rc::new(Default::default());
    let slot: Rc<Cell<Option<Signals>>> = Rc::new(Cell::new(None));
    let (log, count, counts, keep) = (taps.clone(), builds.clone(), evals.clone(), slot.clone());
    let app = TestApp::from_config(config(), move || {
        let (chosen, enabled) = (signal(usize::MAX), signal(true));
        keep.set(Some((chosen, enabled)));
        move |cx: &mut BuildCx| -> ElementId {
            count.set(count.get() + 1);
            // A memo of `chosen == index`, so a change of the choice runs two rows.
            let pick = |i: usize| {
                let (same, counts) = (memo(move || chosen.get() == i), counts.clone());
                move || {
                    counts[i].set(counts[i].get() + 1);
                    same.get()
                }
            };
            let tap = |i: usize| {
                let log = log.clone();
                move || log.borrow_mut().push(i)
            };
            let rows = vec![
                list_row("List")
                    .subtitle("10,000 rows")
                    .value("10,000")
                    .chevron()
                    .icon_tile(icons::LIST, ColorRole::TileBlue)
                    .selected(pick(0))
                    .on_tap(tap(0)),
                list_row("Fields")
                    .subtitle("Text and secrets")
                    .chevron()
                    .icon_tile(icons::TEXT_CURSOR_INPUT, ColorRole::TileOrange)
                    .selected(pick(1))
                    .on_tap(tap(1)),
                list_row("About"),
                list_row("Notes")
                    .selected(pick(3))
                    .enabled(enabled)
                    .on_tap(tap(3)),
            ];
            column((list_section("Pages", rows).count("4"),))
                .padding(MARGIN)
                .build(cx)
        }
    });
    let (chosen, enabled) = slot.get().expect("built");
    Fixture {
        app,
        chosen,
        enabled,
        taps,
        builds,
        evals,
    }
}

fn key(app: &mut TestApp, key: Key) -> bool {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()))
}

fn row(name: &str) -> Finder {
    Finder::label(name).and_role(Role::ListItem)
}

/// The accessibility node the finder matches.
fn node_of(app: &mut TestApp, find: &Finder) -> Node {
    let id = app.node(find).id;
    let tree = app.tree().clone();
    tree.nodes
        .into_iter()
        .find(|(node, _)| *node == id)
        .expect("in the tree")
        .1
}

fn glass_colors(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect()
}

/// The quads in the colour of `role`, light theme.
fn quads_of(app: &TestApp, role: ColorRole) -> Vec<QuadInstance> {
    let want = premul(default_theme(false).colors.get(role));
    quads(app).into_iter().filter(|q| q.fill == want).collect()
}

/// The row-sized quads in the colour of `role`: not the 1 dp lines, which `Separator` shares with
/// `FillPressed` in Soft.
fn row_fills(app: &TestApp, role: ColorRole) -> Vec<QuadInstance> {
    quads_of(app, role)
        .into_iter()
        .filter(|q| q.bounds[3] > 4.0 * SCALE)
        .collect()
}

/// The group's quad: the section's card.
fn group(app: &TestApp) -> QuadInstance {
    quads_of(app, ColorRole::Surface)
        .into_iter()
        .max_by(|a, b| a.bounds[3].total_cmp(&b.bounds[3]))
        .expect("the group")
}

/// The separator quads, top to bottom: the 1 dp lines in the `Separator` colour.
fn separators(app: &TestApp) -> Vec<QuadInstance> {
    let mut lines: Vec<_> = quads_of(app, ColorRole::Separator)
        .into_iter()
        .filter(|q| q.bounds[3] == SCALE)
        .collect();
    lines.sort_by(|a, b| a.bounds[1].total_cmp(&b.bounds[1]));
    lines
}

/// The middle of the row, in dp.
fn middle(f: &mut Fixture, name: &str) -> (f32, f32) {
    f.app.node(&row(name)).middle_dp()
}

/// A finger down at `at`, held.
fn down(f: &mut Fixture, at: (f32, f32)) {
    let now = f.app.now_ns();
    f.app.app_mut().pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        at.0 * SCALE,
        at.1 * SCALE,
        now,
    ));
}

/// A finger down at the middle of the row, held.
fn press(f: &mut Fixture, name: &str) -> (f32, f32) {
    let at = middle(f, name);
    down(f, at);
    at
}

fn lift(f: &mut Fixture, at: (f32, f32)) {
    let now = f.app.now_ns();
    f.app.app_mut().pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        at.0 * SCALE,
        at.1 * SCALE,
        now,
    ));
}

// ---- the tree ----

#[test]
fn section_is_a_list_with_its_count() {
    let mut f = fixture();
    let list = node_of(&mut f.app, &Finder::label("Pages").and_role(Role::List));
    assert_eq!(list.size_of_set(), Some(4));
}

#[test]
fn section_label_is_read_once() {
    let mut f = fixture();
    assert_eq!(f.app.nodes(&Finder::label("Pages")).len(), 1, "the list");
    assert_eq!(f.app.nodes(&Finder::label("4")).len(), 0, "the count");
    assert_eq!(
        f.app.nodes(&Finder::role(Role::Label)).len(),
        0,
        "no text of the header or the rows is a node"
    );
    assert_eq!(f.app.nodes(&Finder::role(Role::ListItem)).len(), 4);
}

#[test]
fn rows_carry_position_value_and_name() {
    let mut f = fixture();
    for (index, name) in ["List", "Fields", "About", "Notes"].iter().enumerate() {
        let node = node_of(&mut f.app, &row(name));
        assert_eq!(node.position_in_set(), Some(index), "{name}");
        assert_eq!(node.size_of_set(), Some(4), "{name}");
    }
    let value = |f: &mut Fixture, name: &str| f.app.value_of(&row(name));
    assert_eq!(
        value(&mut f, "List").as_deref(),
        Some("10,000 rows, 10,000")
    );
    assert_eq!(value(&mut f, "Fields").as_deref(), Some("Text and secrets"));
    assert_eq!(value(&mut f, "Notes"), None);
    assert_eq!(node_of(&mut f.app, &row("List")).is_selected(), Some(false));
    assert_eq!(node_of(&mut f.app, &row("About")).is_selected(), None);
}

#[test]
fn leading_and_value_are_not_nodes_of_their_own() {
    let mut f = fixture();
    assert_eq!(f.app.nodes(&Finder::label("10,000")).len(), 0, "the value");
    assert_eq!(f.app.nodes(&Finder::label("10,000 rows")).len(), 0);
    assert_eq!(
        f.app.nodes(&Finder::role(Role::Image)).len(),
        0,
        "the tiles"
    );
    assert_eq!(f.app.nodes(&Finder::role(Role::Button)).len(), 0);
}

#[test]
fn label_replaces_the_name_and_keeps_position_and_set_size() {
    let mut app = TestApp::from_config(config(), || {
        column((list_section(
            "Frames",
            vec![
                list_row("top").label("S2 Card feed: top").on_tap(|| {}),
                list_row("bottom").label("S2 Card feed: bottom"),
            ],
        ),))
    });
    let named = Finder::label("S2 Card feed: bottom").and_role(Role::ListItem);
    let node = node_of(&mut app, &named);
    assert_eq!(
        (node.position_in_set(), node.size_of_set()),
        (Some(1), Some(2))
    );
    let tappable = node_of(
        &mut app,
        &Finder::label("S2 Card feed: top").and_role(Role::ListItem),
    );
    assert_eq!(tappable.position_in_set(), Some(0));
    assert!(tappable.supports_action(Action::Click), "still clickable");
    assert_eq!(
        app.nodes(&Finder::label("top")).len(),
        0,
        "the shown text is not a node"
    );
    assert_eq!(app.nodes(&Finder::label("bottom")).len(), 0);
}

#[test]
fn row_without_on_tap_is_a_label() {
    let mut f = fixture();
    let about = node_of(&mut f.app, &row("About"));
    assert_eq!(about.role(), Role::ListItem, "a list item, not a button");
    assert!(!about.supports_action(Action::Click), "nothing to click");
    assert!(!about.is_disabled(), "it is not disabled, it is plain");
    let list = node_of(&mut f.app, &row("List"));
    assert!(list.supports_action(Action::Click));
    assert_eq!(list.role(), Role::ListItem, "a tappable row keeps the role");
}

// ---- taps and keys ----

#[test]
fn rows_open_by_tap_enter_and_space() {
    let mut f = fixture();
    f.app.tap(&row("Fields"));
    assert_eq!(*f.taps.borrow(), [1], "touch");
    assert!(key(&mut f.app, Key::Tab), "the first stop");
    assert!(key(&mut f.app, Key::Enter));
    assert_eq!(*f.taps.borrow(), [1, 0], "Enter on List");
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::Char(' ')));
    assert_eq!(*f.taps.borrow(), [1, 0, 1], "Space on Fields");
    f.app.accessibility_click(&row("Notes"));
    assert_eq!(*f.taps.borrow(), [1, 0, 1, 3], "a screen reader");
}

#[test]
fn row_without_on_tap_is_not_a_stop() {
    let mut f = fixture();
    let ids = ["List", "Fields", "Notes"].map(|name| f.app.node(&row(name)).id);
    let at = |app: &mut TestApp| app.app_mut().accessibility_tree().focus;
    for expected in ids {
        assert!(key(&mut f.app, Key::Tab));
        assert_eq!(at(&mut f.app), expected);
    }
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(at(&mut f.app), ids[0], "About is skipped; the focus wraps");
    f.app.tap(&row("About"));
    assert_eq!(*f.taps.borrow(), []);
}

#[test]
fn a_disabled_row_ignores_taps_and_keys() {
    let mut f = fixture();
    let enabled = f.enabled;
    f.app.update(|| enabled.set(false));
    f.app.frame();
    f.app.tap(&row("Notes"));
    assert!(
        !f.app.accessibility_action(&row("Notes"), Action::Click),
        "refused"
    );
    assert_eq!(*f.taps.borrow(), []);
    assert!(f.app.node(&row("Notes")).disabled);
    let at = |app: &mut TestApp| app.app_mut().accessibility_tree().focus;
    let notes = f.app.node(&row("Notes")).id;
    for _ in 0..4 {
        key(&mut f.app, Key::Tab);
        assert_ne!(at(&mut f.app), notes, "never a stop while disabled");
    }
    f.app.update(|| enabled.set(true));
    f.app.frame();
    f.app.tap(&row("Notes"));
    assert_eq!(*f.taps.borrow(), [3]);
}

// ---- the drawing ----

#[test]
fn soft_section_draws_the_card_level() {
    let f = fixture();
    let (t, g) = (default_theme(false), group(&f.app));
    assert_eq!(g.radii, [t.levels.card.radius * SCALE; 4]);
    assert_eq!(t.levels.card.radius, 16.0);
    assert_eq!(g.border_width, SCALE, "a 1 dp line");
    assert_eq!(g.border, premul(t.colors.separator));
    assert!(
        testing::instances(f.app.scene()).shadows.is_empty(),
        "no shadow"
    );
}

#[test]
fn separators_stop_at_the_last_row() {
    let f = fixture();
    assert_eq!(separators(&f.app).len(), 3, "four rows, three lines");
}

#[test]
fn a_separator_starts_at_the_text_of_the_row_below() {
    let f = fixture();
    let (list, left) = (default_theme(false).controls.list, group(&f.app).bounds[0]);
    let starts: Vec<f32> = separators(&f.app)
        .iter()
        .map(|q| (q.bounds[0] - left) / SCALE)
        .collect();
    let under_tile = list.row_padding + list.leading_size + list.leading_gap;
    assert_eq!(
        starts,
        [under_tile, list.separator_inset, list.separator_inset]
    );
    let right = group(&f.app).bounds[0] + group(&f.app).bounds[2];
    let sep = &separators(&f.app)[0];
    assert!(
        sep.bounds[0] + sep.bounds[2] >= right - 3.0 * SCALE,
        "to the end"
    );
}

#[test]
fn a_switch_row_in_a_section_gets_the_default_separator() {
    let mut app = TestApp::from_config(config(), || {
        column((list_section(
            "Settings",
            (
                switch_row("Reduce motion")
                    .toggled(|| false)
                    .on_change(|_| {}),
                list_row("Theme"),
            ),
        ),))
        .padding(MARGIN)
    });
    app.settle();
    let left = group(&app).bounds[0];
    let lines = separators(&app);
    assert_eq!(lines.len(), 1);
    let inset = default_theme(false).controls.list.separator_inset;
    assert_eq!((lines[0].bounds[0] - left) / SCALE, inset);
    assert_eq!(app.nodes(&Finder::label("Settings")).len(), 1);
}

#[test]
fn soft_tile_is_neutral_for_every_role() {
    let roles = [
        ColorRole::TileBlue,
        ColorRole::TileOrange,
        ColorRole::TilePurple,
        ColorRole::TileIndigo,
        ColorRole::TileGreen,
    ];
    let rows: Vec<ListRow> = roles
        .iter()
        .map(|role| list_row("Page").icon_tile(icons::LIST, *role))
        .collect();
    let mut app = TestApp::from_config(config(), move || column((list_section("Pages", rows),)));
    app.settle();
    let c = default_theme(false).colors;
    let tiles: Vec<_> = quads(&app)
        .into_iter()
        .filter(|q| q.radii == [9.0 * SCALE; 4] && q.bounds[2] == 32.0 * SCALE)
        .collect();
    assert_eq!(tiles.len(), 5, "five tiles");
    for tile in tiles {
        assert_eq!(tile.fill, premul(c.fill), "Soft's tiles are all Fill");
        assert_eq!(tile.border_width, SCALE);
        assert_eq!(tile.border, premul(c.separator));
    }
    for role in roles {
        assert_eq!(c.get(role), c.fill);
    }
}

#[test]
fn selected_row_draws_the_tint_and_check() {
    let mut f = fixture();
    let (c, chosen) = (default_theme(false).colors, f.chosen);
    let tinted = |f: &Fixture| row_fills(&f.app, ColorRole::AccentTint).len();
    let checks = |f: &Fixture| {
        glass_colors(&f.app)
            .iter()
            .filter(|g| **g == premul(c.primary))
            .count()
    };
    assert_eq!((tinted(&f), checks(&f)), (0, 0), "no choice, no check");
    f.app.update(|| chosen.set(1));
    f.app.settle();
    assert_eq!(tinted(&f), 1, "the chosen row");
    assert_eq!(checks(&f), 1, "and its check");
    assert_eq!(
        node_of(&mut f.app, &row("Fields")).is_selected(),
        Some(true)
    );
    let at = press(&mut f, "Fields");
    f.app.settle();
    assert_eq!(
        row_fills(&f.app, ColorRole::AccentTintStrong).len(),
        1,
        "pressed"
    );
    lift(&mut f, at);
    f.app.settle();
}

/// Two selectable rows with a time at the end, "Kept" with the default end check and "Tight" with
/// none, both selected while the signal reads true.
fn end_check_fixture() -> (TestApp, Signal<bool>) {
    let slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let keep = slot.clone();
    let app = TestApp::from_config(config(), move || {
        let on = signal(false);
        keep.set(Some(on));
        move |cx: &mut BuildCx| -> ElementId {
            let rows = vec![
                list_row("Kept")
                    .value("09:41")
                    .selected(move || on.get())
                    .on_tap(|| {}),
                list_row("Tight")
                    .value("09:41")
                    .selected(move || on.get())
                    .end_check(false)
                    .on_tap(|| {}),
            ];
            column((list_section("Rows", rows),))
                .padding(MARGIN)
                .build(cx)
        }
    });
    (app, slot.get().expect("built"))
}

/// The right edge of the muted glyphs inside the row's box, in physical pixels: the time's end.
fn time_end_px(app: &mut TestApp, name: &str) -> f32 {
    let bounds = app.node(&row(name)).bounds_dp;
    let (top, bottom) = (bounds.y0 as f32 * SCALE, bounds.y1 as f32 * SCALE);
    let muted = premul(default_theme(false).colors.on_surface_muted);
    testing::instances(app.scene())
        .glyphs
        .iter()
        .filter(|g| g.color == muted && g.bounds[1] >= top && g.bounds[1] <= bottom)
        .map(|g| g.bounds[0] + g.bounds[2])
        .fold(f32::MIN, f32::max)
}

#[test]
fn a_row_without_an_end_check_draws_none_and_keeps_no_room() {
    let (mut app, on) = end_check_fixture();
    app.update(|| on.set(true));
    app.settle();
    let primary = premul(default_theme(false).colors.primary);
    let checks = glass_colors(&app).iter().filter(|g| **g == primary).count();
    assert_eq!(checks, 1, "only the row with the default end check");
    assert_eq!(
        row_fills(&app, ColorRole::AccentTint).len(),
        2,
        "both tinted"
    );
    assert_eq!(
        node_of(&mut app, &row("Tight")).is_selected(),
        Some(true),
        "and both selected to accessibility services"
    );
    let list = default_theme(false).controls.list;
    let room = (16.0 + list.leading_gap) * SCALE;
    let (kept, tight) = (
        time_end_px(&mut app, "Kept"),
        time_end_px(&mut app, "Tight"),
    );
    assert!(
        (tight - kept - room).abs() < 1.0,
        "the time sits {} px further out, not {room}",
        tight - kept
    );
}

#[test]
fn pressing_shows_the_pressed_fill_without_a_rebuild() {
    let mut f = fixture();
    assert!(row_fills(&f.app, ColorRole::FillPressed).is_empty());
    let at = press(&mut f, "List");
    f.app.settle();
    assert_eq!(row_fills(&f.app, ColorRole::FillPressed).len(), 1);
    lift(&mut f, at);
    f.app.settle();
    assert!(
        row_fills(&f.app, ColorRole::FillPressed).is_empty(),
        "released"
    );
    assert_eq!(f.builds.get(), 1);
    let at = press(&mut f, "About");
    f.app.settle();
    assert!(
        row_fills(&f.app, ColorRole::FillPressed).is_empty(),
        "no press on plain text"
    );
    lift(&mut f, at);
}

#[test]
fn first_and_last_rows_follow_the_group_corners() {
    let mut f = fixture();
    let edge = 16.0 * SCALE;
    let radii = |f: &mut Fixture, name: &str| {
        let at = press(f, name);
        f.app.settle();
        let q = row_fills(&f.app, ColorRole::FillPressed);
        lift(f, at);
        f.app.settle();
        q[0].radii
    };
    assert_eq!(radii(&mut f, "List"), [edge, edge, 0.0, 0.0], "the first");
    assert_eq!(radii(&mut f, "Fields"), [0.0; 4], "one between");
    assert_eq!(radii(&mut f, "Notes"), [0.0, 0.0, edge, edge], "the last");
}

#[test]
fn a_row_outside_a_section_has_square_corners() {
    // A row in no section, as in a virtual list, has no group corners to follow.
    let mut app = TestApp::from_config(config(), || {
        column((list_row("Alone").selected(|| true).on_tap(|| {}),)).padding(MARGIN)
    });
    app.settle();
    let fills = row_fills(&app, ColorRole::AccentTint);
    assert_eq!(fills.len(), 1, "the selected row's tint");
    assert_eq!(fills[0].radii, [0.0; 4], "no corners outside a section");
}

#[test]
fn focused_row_draws_the_inset_ring() {
    let mut f = fixture();
    let (c, controls) = (default_theme(false).colors, default_theme(false).controls);
    let rings = |f: &Fixture| -> Vec<QuadInstance> {
        quads(&f.app)
            .into_iter()
            .filter(|q| q.fill[3] == 0.0 && q.border == premul(c.focus))
            .collect()
    };
    assert!(rings(&f).is_empty());
    assert!(key(&mut f.app, Key::Tab));
    f.app.settle();
    let found = rings(&f);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].border_width, controls.focus_ring_width * SCALE);
    let g = group(&f.app);
    assert!(
        found[0].bounds[0] >= g.bounds[0]
            && found[0].bounds[0] + found[0].bounds[2] <= g.bounds[0] + g.bounds[2],
        "inside the group: {:?} in {:?}",
        found[0].bounds,
        g.bounds
    );
}

#[test]
fn count_and_value_are_muted_text() {
    let mut app = TestApp::from_config(config(), || {
        column((list_section("Pages", vec![list_row("A").value("9").on_tap(|| {})]).count("9"),))
    });
    app.settle();
    let c = default_theme(false).colors;
    let colors = glass_colors(&app);
    assert!(colors.contains(&premul(c.on_surface_muted)));
    assert!(
        !colors.contains(&premul(c.on_surface_faint)),
        "the faint colour is not information"
    );
}

// ---- the row height ----

fn theme_at(density: Density) -> Theme {
    DEFAULT_LOOK.theme(LookInput::new(false, density, false, false, false))
}

#[test]
fn row_height_function_matches_the_drawn_row() {
    for density in [Density::Touch, Density::Compact] {
        for font_scale in [1.0, 1.3, 2.0, 3.0] {
            let mut app = TestApp::from_config(config(), || {
                column((
                    list_row("One line").truncate(),
                    list_row("Two lines").subtitle("Below").truncate(),
                ))
            });
            app.app_mut().set_density(density);
            app.app_mut().set_font_scale(font_scale);
            app.settle();
            for (name, lines) in [("One line", 1), ("Two lines", 2)] {
                let b = app.node(&Finder::label(name)).bounds_dp;
                let drawn = (b.y1 - b.y0) as f32;
                let want = list_row_height(&theme_at(density), font_scale, lines);
                assert!(
                    (drawn - want).abs() < 0.75,
                    "{density:?} at {font_scale}, {lines} lines: {drawn} against {want}"
                );
            }
        }
    }
}

#[test]
fn the_row_height_follows_the_look_and_the_target() {
    let t = theme_at(Density::Touch);
    assert_eq!(list_row_height(&t, 1.0, 1), t.controls.list.one_line_height);
    assert_eq!(list_row_height(&t, 1.0, 2), t.controls.list.two_line_height);
    assert!(list_row_height(&t, 3.0, 2) > list_row_height(&t, 2.0, 2));
    assert_eq!(
        list_row_height(&t, f32::NAN, 1),
        list_row_height(&t, 1.0, 1)
    );
    let c = theme_at(Density::Compact);
    assert_eq!(list_row_height(&c, 1.0, 2), c.controls.list.two_line_height);
}

#[test]
fn truncate_cuts_each_text_to_one_line() {
    let long = "A title that is long enough to wrap onto several lines in a row of 400 dp, \
                and then wrap again and again";
    let height = |truncate: bool| {
        let mut app = TestApp::from_config(config(), move || {
            let row = list_row(long);
            column((if truncate { row.truncate() } else { row },))
        });
        let b = app.node(&Finder::label(long)).bounds_dp;
        (b.y1 - b.y0) as f32
    };
    let t = default_theme(false);
    assert_eq!(height(true), list_row_height(&t, 1.0, 1), "one line");
    assert!(height(false) > height(true), "it wraps without");
}

// ---- rule 11 ----

#[test]
fn list_at_rest_wants_no_frame() {
    let mut f = fixture();
    f.app.settle();
    f.app.assert_steady();
    f.app.assert_at_rest();
}

/// The heap operations of a finger going down on a row and the frame after it, and of the lift and
/// its frame. Found by running the test once. They were 36 and 11 before the fill's binding
/// read the row's hover strength (2026-12-16), and 37 and 12 before effect and memo reruns kept
/// their lists' room (2026-12-17).
const PRESS_OPS: u64 = 24;
const RELEASE_OPS: u64 = 1;

#[test]
fn row_press_costs_its_pinned_count() {
    let mut f = fixture();
    f.app.settle();
    let at = middle(&mut f, "List");
    // The event reruns the fill's binding, and the frame draws it: both are counted.
    let (drawn, pressing) = heap::count(|| {
        down(&mut f, at);
        f.app.frame()
    });
    assert!(drawn, "the press is drawn");
    assert_eq!(pressing, PRESS_OPS, "the press and its frame");
    f.app.settle();
    let (drawn, lifting) = heap::count(|| {
        lift(&mut f, at);
        f.app.frame()
    });
    assert!(drawn, "the release is drawn");
    assert_eq!(lifting, RELEASE_OPS, "the release and its frame");
    f.app.settle();
    f.app.assert_steady();
}

/// How many times a row reads its `selected` when its choice changes: the fill, the check and
/// the accessibility node. Found by running the test once.
const READS_PER_CHANGED_ROW: u32 = 3;

#[test]
fn selection_change_reruns_two_rows_only() {
    let mut f = fixture();
    f.app.settle();
    let reads = |f: &Fixture| -> Vec<u32> { f.evals.iter().map(Cell::get).collect() };
    let chosen = f.chosen;
    let start = reads(&f);
    f.app.update(|| chosen.set(0));
    f.app.settle();
    let after_first: Vec<u32> = reads(&f).iter().zip(&start).map(|(a, b)| a - b).collect();
    assert_eq!(after_first, [READS_PER_CHANGED_ROW, 0, 0, 0], "one row");
    f.app.update(|| chosen.set(1));
    f.app.settle();
    let both: Vec<u32> = reads(&f).iter().zip(&start).map(|(a, b)| a - b).collect();
    assert_eq!(
        both,
        [2 * READS_PER_CHANGED_ROW, READS_PER_CHANGED_ROW, 0, 0],
        "the old and the new row, nothing else"
    );
    f.app.assert_steady();
}

#[test]
fn dark_mode_repaints_the_list_without_rebuild() {
    let mut f = fixture();
    let before = f.app.counts();
    let tile = |f: &Fixture, dark: bool| {
        let want = premul(default_theme(dark).colors.fill);
        quads(&f.app).iter().any(|q| q.fill == want)
    };
    f.app.app_mut().set_system_dark(true);
    f.app.settle();
    assert!(tile(&f, true), "the dark colours");
    let after = f.app.counts();
    assert_eq!(after.live_reactive_nodes, before.live_reactive_nodes);
    assert_eq!(after.live_elements, before.live_elements);
    f.app.app_mut().set_density(Density::Compact);
    f.app.settle();
    assert_eq!(f.builds.get(), 1, "built once");
    assert_eq!(f.app.counts().live_elements, before.live_elements);
}

#[test]
fn rows_follow_font_scale_without_rebuild() {
    let mut f = fixture();
    let height = |f: &mut Fixture| {
        let b = f.app.node(&row("List")).bounds_dp;
        b.y1 - b.y0
    };
    let plain = height(&mut f);
    f.app.app_mut().set_font_scale(2.0);
    f.app.settle();
    assert!(height(&mut f) > plain, "the row grows with its text");
    assert_eq!(f.builds.get(), 1);
}

#[test]
fn rows_follow_bold_text_without_rebuild() {
    let mut f = fixture();
    let uvs = |f: &Fixture| -> Vec<[f32; 4]> {
        testing::instances(f.app.scene())
            .glyphs
            .iter()
            .map(|g| g.uv)
            .collect()
    };
    let regular = uvs(&f);
    f.app.app_mut().set_font_weight_adjustment(300);
    f.app.settle();
    assert_ne!(regular, uvs(&f), "bold glyphs");
    assert_eq!(f.builds.get(), 1);
}

#[test]
fn tile_list_at_rest_allocates_nothing() {
    let mut app = TestApp::from_config(config(), || {
        let height = list_row_height(&default_theme(false), 1.0, 2);
        virtual_list(
            || 200,
            height,
            move |index| {
                list_row(format!("Row {index}"))
                    .subtitle("Item")
                    .value("09:41")
                    .icon_tile(icons::LIST, ColorRole::TileBlue)
                    .truncate()
                    .on_tap(|| {})
            },
        )
    });
    app.settle();
    assert!(app.shows(&Finder::label("Row 1")));
    app.assert_steady();
    app.assert_at_rest();
}
