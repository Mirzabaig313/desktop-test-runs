//! The filter chips: the tree, taps and keys, the targets, the roles a chosen chip draws, the
//! sideways scroll, and rule 11 at rest and on a choice.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::Role;
use framebind_core::testing;
use framebind_core::{
    Density, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase, Signal, signal,
};
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::premul;
use crate::{
    ColorRole, MAX_CHIPS, SOFT, TypeRole, chip, chip_row, column, default_theme, icons, text,
};

const NAMES: [&str; 4] = ["All", "Today", "Starred", "Archived"];

/// The choice and the enabled flag of the fixture.
type Signals = (Signal<usize>, Signal<bool>);

/// The app of one row of four chips named "Filter", the choice, the enabled flag, the log of
/// the chosen indices and the count of builds.
struct Fixture {
    app: TestApp,
    choice: Signal<usize>,
    enabled: Signal<bool>,
    taps: Rc<RefCell<Vec<usize>>>,
    builds: Rc<Cell<u32>>,
}

fn config(width_px: u32) -> TestAppConfig {
    TestAppConfig {
        width_px,
        height_px: 800,
        scale: 1.0,
        ..TestAppConfig::default()
    }
}

fn fixture_in(width_px: u32) -> Fixture {
    let taps = Rc::new(RefCell::new(Vec::new()));
    let builds = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signals>>> = Rc::new(Cell::new(None));
    let (log, count, keep) = (taps.clone(), builds.clone(), slot.clone());
    let app = TestApp::from_config(config(width_px), move || {
        let (choice, enabled) = (signal(0_usize), signal(true));
        keep.set(Some((choice, enabled)));
        count.set(count.get() + 1);
        let chips: Vec<_> = NAMES
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let log = log.clone();
                chip(*name)
                    .selected(move || choice.get() == i)
                    .enabled(enabled)
                    .on_tap(move || {
                        log.borrow_mut().push(i);
                        choice.set(i);
                    })
            })
            .collect();
        column((chip_row(chips).label("Filter"),))
    });
    let (choice, enabled) = slot.get().expect("built");
    Fixture {
        app,
        choice,
        enabled,
        taps,
        builds,
    }
}

fn fixture() -> Fixture {
    let mut f = fixture_in(400);
    f.app.settle();
    f
}

fn find(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Button)
}

fn key(app: &mut TestApp, key: Key) -> bool {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()))
}

fn at_dp(f: &mut Fixture, name: &str) -> (f64, f64, f64, f64) {
    let b = f.app.node(&find(name)).bounds_dp;
    (b.x0, b.y0, b.x1, b.y1)
}

// ---- the tree, taps and keys ----

#[test]
fn chips_are_buttons_with_selection_and_position() {
    let mut f = fixture();
    f.app.node(&Finder::label("Filter"));
    let tree = f.app.tree().clone();
    for (i, name) in NAMES.iter().enumerate() {
        let node = f.app.node(&find(name));
        let (_, n) = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == node.id)
            .expect("in tree");
        assert_eq!(n.is_selected(), Some(i == 0), "{name}");
        assert_eq!(n.position_in_set(), Some(i), "{name}");
        assert_eq!(n.size_of_set(), Some(4), "{name}");
    }
    assert_eq!(f.app.nodes(&Finder::role(Role::Button)).len(), 4, "once");
}

#[test]
fn chips_open_by_tap_enter_and_space() {
    let mut f = fixture();
    f.app.tap(&find("Today"));
    assert_eq!(*f.taps.borrow(), [1], "a tap");
    f.app.accessibility_click(&find("Starred"));
    assert_eq!(*f.taps.borrow(), [1, 2], "a screen reader's click");
    // Tab enters at the chosen chip (Starred); Left moves to Today, Enter and Space choose.
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::Left));
    assert!(key(&mut f.app, Key::Enter));
    f.app.frame();
    assert_eq!(*f.taps.borrow(), [1, 2, 1], "Enter");
    assert!(key(&mut f.app, Key::Right));
    assert!(key(&mut f.app, Key::Char(' ')));
    f.app.frame();
    assert_eq!(*f.taps.borrow(), [1, 2, 1, 2], "Space");
}

#[test]
fn the_chips_are_one_tab_stop_entered_at_the_choice() {
    let mut app = TestApp::from_config(config(400), || {
        let choice = signal(2_usize);
        let chips: Vec<_> = NAMES
            .iter()
            .enumerate()
            .map(|(i, n)| {
                chip(*n)
                    .selected(move || choice.get() == i)
                    .on_tap(move || choice.set(i))
            })
            .collect();
        column((chip_row(chips), crate::button("After").on_tap(|| {})))
    });
    let [all, today, starred, after] =
        ["All", "Today", "Starred", "After"].map(|name| app.node(&find(name)).id);
    let at = |app: &mut TestApp| app.app_mut().accessibility_tree().focus;
    assert!(key(&mut app, Key::Tab));
    assert_eq!(at(&mut app), starred, "Tab enters at the chosen chip");
    assert!(key(&mut app, Key::Tab));
    assert_eq!(at(&mut app), after, "and leaves in one step");
    assert!(app.app_mut().key_event(KeyEvent::new(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        }
    )));
    assert_eq!(
        at(&mut app),
        starred,
        "Shift+Tab enters at the chosen one too"
    );
    for expected in [today, all] {
        assert!(key(&mut app, Key::Left));
        assert_eq!(at(&mut app), expected);
    }
    assert!(!key(&mut app, Key::Left), "the arrows stop at the first");
}

#[test]
fn a_chip_alone_is_a_selectable_button() {
    let mut app = TestApp::from_config(config(400), || {
        column((chip("Starred")
            .icon(icons::STAR)
            .selected(|| true)
            .on_tap(|| {}),))
    });
    let node = app.node(&find("Starred"));
    let tree = app.tree().clone();
    let (_, n) = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == node.id)
        .expect("in tree");
    assert_eq!(n.is_selected(), Some(true));
    assert_eq!(n.position_in_set(), None, "no position without a row");
}

#[test]
fn disabled_chip_ignores_taps() {
    let mut f = fixture();
    let enabled = f.enabled;
    f.app.update(|| enabled.set(false));
    f.app.frame();
    f.app.tap(&find("Today"));
    assert!(
        !f.app
            .accessibility_action(&find("Today"), accesskit::Action::Click)
    );
    assert!(!key(&mut f.app, Key::Tab), "nothing to focus");
    assert!(f.taps.borrow().is_empty(), "{:?}", f.taps.borrow());
    assert!(f.app.node(&find("Today")).disabled);
    f.app.update(|| enabled.set(true));
    f.app.frame();
    f.app.tap(&find("Today"));
    assert_eq!(*f.taps.borrow(), [1], "enabled again chooses");
}

#[test]
fn a_chip_with_no_tap_is_disabled() {
    let mut app = TestApp::from_config(config(400), || column((chip("Plain"),)));
    assert!(app.node(&find("Plain")).disabled);
}

#[test]
fn more_chips_than_the_limit_are_cut() {
    let mut app = TestApp::from_config(config(3000), || {
        let names: Vec<String> = (0..MAX_CHIPS + 3).map(|i| format!("Chip {i}")).collect();
        column((chip_row(
            names.iter().map(|n| chip(n.clone()).on_tap(|| {})),
        ),))
    });
    assert_eq!(app.nodes(&Finder::role(Role::Button)).len(), MAX_CHIPS);
}

// ---- targets and the look's tokens ----

/// A tap `above` dp over the top edge of "Today" lands on it or misses it.
fn tap_above(f: &mut Fixture, above: f64) -> bool {
    let (x0, y0, x1, _) = at_dp(f, "Today");
    let before = f.taps.borrow().len();
    f.app.tap_at(((x0 + x1) / 2.0) as f32, (y0 - above) as f32);
    let hit = f.taps.borrow().len() > before;
    let choice = f.choice;
    f.app.update(|| choice.set(0));
    f.app.frame();
    hit
}

#[test]
fn touch_chip_meets_the_touch_target() {
    // Soft at Touch: a 32 dp chip in a 48 dp target, 8 dp over and under.
    let mut f = fixture();
    let (_, y0, _, y1) = at_dp(&mut f, "Today");
    assert_eq!(y1 - y0, 32.0, "drawn at the chip height");
    assert!(tap_above(&mut f, 6.0), "inside the 48 dp target");
    assert!(!tap_above(&mut f, 10.0), "outside it");
}

#[test]
fn compact_chip_meets_the_compact_target() {
    let mut f = fixture();
    f.app.app_mut().set_density(Density::Compact);
    f.app.settle();
    let (_, y0, _, y1) = at_dp(&mut f, "Today");
    assert_eq!(y1 - y0, 24.0, "24 dp at Compact, which is the target");
    assert!(!tap_above(&mut f, 3.0), "no outset at Compact");
}

#[test]
fn tap_outside_the_drawn_box_still_chooses() {
    let mut f = fixture();
    let (x0, y0, x1, y1) = at_dp(&mut f, "Starred");
    f.app.tap_at(((x0 + x1) / 2.0) as f32, (y1 + 5.0) as f32);
    assert_eq!(*f.taps.borrow(), [2], "under the chip");
    f.app.tap_at(((x0 + x1) / 2.0) as f32, (y0 - 5.0) as f32);
    assert_eq!(*f.taps.borrow(), [2, 2], "over the chip");
}

#[test]
fn chips_keep_the_style_gap() {
    let mut f = fixture();
    let (_, _, all_end, _) = at_dp(&mut f, "All");
    let (today_start, ..) = at_dp(&mut f, "Today");
    assert_eq!(today_start - all_end, 8.0, "Soft Touch");
}

/// The quad a chip draws, from the one whose box matches the chip's node.
fn quad_of(f: &mut Fixture, name: &str) -> framebind_render::instances::QuadInstance {
    let (x0, y0, ..) = at_dp(f, name);
    testing::instances(f.app.scene())
        .quads
        .into_iter()
        .find(|q| (q.bounds[0] - x0 as f32).abs() < 0.6 && (q.bounds[1] - y0 as f32).abs() < 0.6)
        .expect("the chip's quad")
}

#[test]
fn selected_chip_draws_the_chip_on_roles() {
    for dark in [false, true] {
        let mut f = fixture();
        f.app.app_mut().set_system_dark(dark);
        f.app.settle();
        let c = default_theme(dark).colors;
        let chosen = quad_of(&mut f, "All");
        assert_eq!(chosen.fill, premul(c.chip_on), "dark {dark}");
        assert_eq!(chosen.border, premul(c.chip_on), "its line too");
        let other = quad_of(&mut f, "Today");
        assert_eq!(other.fill, premul(c.surface), "dark {dark}");
        assert_eq!(other.border, premul(c.outline), "dark {dark}");
        assert_eq!(other.border_width, 1.0);
        assert_eq!(other.radii, [999.0; 4], "a capsule");
        // The labels: "All" in OnChipOn, the other three in OnSurface.
        let label_colors = |role| {
            let mut reference = TestApp::from_config(config(400), move || {
                column((text("All").style(TypeRole::Label).color(role),))
            });
            reference.app_mut().set_system_dark(dark);
            reference.settle();
            glyph_colors(&reference)[0]
        };
        let colors = glyph_colors(&f.app);
        assert_eq!(colors[0], label_colors(ColorRole::OnChipOn), "dark {dark}");
        let rest = label_colors(ColorRole::OnSurface);
        assert!(colors[3..].iter().all(|c| *c == rest), "dark {dark}");
    }
}

/// The colours of the glyphs of the last frame, in tree order.
fn glyph_colors(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect()
}

#[test]
fn pressed_chip_draws_the_pressed_fill() {
    let mut f = fixture();
    let (x0, y0, x1, y1) = at_dp(&mut f, "Today");
    let (x, y) = (((x0 + x1) / 2.0) as f32, ((y0 + y1) / 2.0) as f32);
    let now = f.app.now_ns();
    f.app
        .app_mut()
        .pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, now));
    // In a scrolling view a press shows late, so a drag is not taken for one.
    f.app.advance_ms(200);
    f.app.frame();
    let want = premul(default_theme(false).colors.fill_pressed);
    assert_eq!(quad_of(&mut f, "Today").fill, want);
}

#[test]
fn glass_like_looks_fill_an_unchosen_chip_with_their_role() {
    use crate::{ColorRole, Look, LookInput, Theme, soft::soft_theme};
    fn filled(input: LookInput) -> Theme {
        let t = soft_theme(input);
        let style = t.controls.chip.with_fill(ColorRole::Fill);
        t.with_controls(t.controls.with_chip(style))
    }
    let mut f = fixture();
    f.app.update(|| crate::set_look(Look::new(filled)));
    f.app.settle();
    assert_eq!(
        quad_of(&mut f, "Today").fill,
        premul(default_theme(false).colors.fill)
    );
    f.app.update(|| crate::set_look(SOFT));
    f.app.settle();
    assert_eq!(
        quad_of(&mut f, "Today").fill,
        premul(default_theme(false).colors.surface)
    );
}

// ---- the sideways scroll ----

#[test]
fn a_row_that_does_not_fit_scrolls_sideways() {
    // 200 dp wide: the last chip is past the edge, and so out of the view.
    let mut f = fixture_in(200);
    f.app.settle();
    assert!(!f.app.shows(&find("Archived")), "past the edge");
    f.app.drag((150.0, 24.0), (20.0, 24.0), 8);
    f.app.settle();
    assert!(f.app.shows(&find("Archived")), "scrolled into view");
    assert!(!f.app.shows(&find("All")), "the first scrolled out");
    assert!(f.taps.borrow().is_empty(), "a drag chose nothing");
}

#[test]
fn the_ring_and_the_target_fit_inside_the_strip() {
    let mut f = fixture();
    let strip = f.app.node(&Finder::label("Filter")).bounds_dp;
    assert_eq!(strip.y1 - strip.y0, 48.0, "the target's height at Touch");
    let (x0, ..) = at_dp(&mut f, "All");
    assert_eq!(x0 - strip.x0, 4.0, "room for the ring at the start");
}

// ---- rule 11 and the look ----

#[test]
fn chip_label_follows_font_scale_without_rebuild() {
    let mut f = fixture_in(3000);
    f.app.settle();
    let (counts, builds) = (f.app.counts(), f.builds.get());
    let ids = |f: &mut Fixture| NAMES.map(|n| f.app.node(&find(n)).id);
    let before = ids(&mut f);
    let height = |f: &mut Fixture| {
        let (_, y0, _, y1) = at_dp(f, "Today");
        y1 - y0
    };
    let plain = height(&mut f);
    f.app.app_mut().set_font_scale(3.0);
    f.app.frame();
    assert!(height(&mut f) > plain, "the chip grows with its label");
    f.app.app_mut().set_system_dark(true);
    f.app.frame();
    f.app.app_mut().set_font_weight_adjustment(300);
    f.app.frame();
    assert_eq!(ids(&mut f), before, "the same elements");
    let now = f.app.counts();
    assert_eq!(now.live_elements, counts.live_elements);
    assert_eq!(now.live_reactive_nodes, counts.live_reactive_nodes);
    assert_eq!(f.builds.get(), builds, "nothing rebuilt");
}

#[test]
fn chip_at_rest_wants_no_frame() {
    let mut f = fixture();
    f.app.assert_at_rest();
    f.app.assert_steady();
    let choice = f.choice;
    f.app.update(|| choice.set(2));
    f.app.settle();
    f.app.assert_steady();
}

/// The heap operations of a tap that chooses a chip and the frame after it: the event writes the
/// choice, which reruns the bindings that read it, then the frame has the two chips that change
/// take their fills, borders and label colours again. Found by running them once.
///
/// History: the pin was 9 (`CHOICE_FRAME_OPS`), counting the frame alone, and is now 120. The
/// tab bar's finisher found that such a count misses what the event itself does (the write that
/// records the choice reruns bindings and effects before the frame), so the test counts the tap
/// together with its frame, as `tab_bar.rs` does. The 111 operations the old pin did not count are
/// the event's own work; their split between the press, the lift and the rerun bindings is not
/// measured. 124 since each chip holds its hover strength (2026-12-16), which the fill's binding reads
/// while the chip is not chosen, 62 since effect and memo reruns keep their lists' room
/// (2026-12-17), and 54 since a set reuses its signal's box (2026-12-18).
const CHOICE_OPS: u64 = 54;

#[test]
fn choosing_a_chip_costs_its_pinned_count() {
    let mut f = fixture();
    let (x, y) = f.app.node(&find("Today")).middle_dp();
    let (_, ops) = heap::count(|| {
        f.app.tap_at(x, y);
        f.app.frame()
    });
    assert_eq!(ops, CHOICE_OPS, "the tap and the frame of the choice");
    f.app.settle();
    f.app.assert_steady();
}
