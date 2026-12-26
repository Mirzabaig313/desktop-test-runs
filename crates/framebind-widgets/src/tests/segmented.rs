//! The segmented control: its tree, taps and keys, targets, tokens in both looks' shapes, the
//! thumb's motion, and rule 11 at rest and on a change.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Role, Toggled};
use framebind_core::testing;
use framebind_core::{BuildCx, Density, ElementId, Key, KeyEvent, Modifiers, Signal, View, signal};
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::{contrast, premul};
use crate::soft::soft_theme;
use crate::{
    ColorRole, Look, MAX_SEGMENTS, SOFT, button, column, default_theme, icons, segment, segmented,
    set_look,
};

const SCALE: f32 = 2.0;
const NAMES: [&str; 3] = ["System", "Light", "Dark"];

/// The choice and the enabled flag of the fixture.
type Signals = (Signal<usize>, Signal<bool>);

/// The app of one segmented control (System, Light, Dark, named "Theme"), its state, and the
/// count of its builds.
struct Fixture {
    app: TestApp,
    choice: Signal<usize>,
    enabled: Signal<bool>,
    changes: Rc<RefCell<Vec<usize>>>,
    builds: Rc<Cell<u32>>,
}

fn config() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 1600,
        scale: SCALE,
        ..TestAppConfig::default()
    }
}

fn fixture() -> Fixture {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let builds = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signals>>> = Rc::new(Cell::new(None));
    let (log, count, keep) = (changes.clone(), builds.clone(), slot.clone());
    let app = TestApp::from_config(config(), move || {
        let (choice, enabled) = (signal(0_usize), signal(true));
        keep.set(Some((choice, enabled)));
        move |cx: &mut BuildCx| -> ElementId {
            count.set(count.get() + 1);
            let log = log.clone();
            column((segmented(NAMES.map(segment))
                .selected(move || choice.get())
                .on_change(move |i| {
                    log.borrow_mut().push(i);
                    choice.set(i);
                })
                .label("Theme")
                .enabled(enabled),))
            .build(cx)
        }
    });
    let (choice, enabled) = slot.get().expect("built");
    Fixture {
        app,
        choice,
        enabled,
        changes,
        builds,
    }
}

fn find(name: &str) -> Finder {
    Finder::label(name).and_role(Role::RadioButton)
}

fn key(app: &mut TestApp, key: Key) -> bool {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()))
}

/// The thumb's left edge in dp, from the quad drawn in the thumb's colour; `None` while none is.
fn thumb_x(app: &TestApp, dark: bool) -> Option<f32> {
    let want = premul(default_theme(dark).colors.segment_thumb);
    testing::instances(app.scene())
        .quads
        .iter()
        .find(|q| q.fill == want)
        .map(|q| q.bounds[0] / SCALE)
}

/// Draws frames until none is wanted; the thumb's left edge in dp after each, and the time the
/// motion took in ms.
fn play(app: &mut TestApp, dark: bool) -> (Vec<f32>, f32) {
    let mut xs = Vec::new();
    let start = app.now_ns();
    while app.frame() {
        xs.push(thumb_x(app, dark).expect("a thumb"));
        assert!(xs.len() < 200, "the thumb never settles");
    }
    (xs, (app.now_ns() - start) as f32 / 1e6)
}

// ---- the tree, taps and keys ----

#[test]
fn a_segmented_control_is_a_radio_group() {
    let mut f = fixture();
    let group = f
        .app
        .node(&Finder::label("Theme").and_role(Role::RadioGroup));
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
        in_tree(group.id).size_of_set(),
        Some(3),
        "the group holds the count"
    );
    for (i, name) in NAMES.iter().enumerate() {
        let node = f.app.node(&find(name));
        let (_, n) = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == node.id)
            .expect("in tree");
        let chosen = if i == 0 {
            Toggled::True
        } else {
            Toggled::False
        };
        assert_eq!(n.toggled(), Some(chosen), "{name}");
        assert_eq!(n.is_selected(), None, "{name}: a radio's choice is toggled");
        assert_eq!(n.position_in_set(), Some(i), "{name}");
        assert_eq!(n.size_of_set(), None, "{name}: the group holds the count");
    }
    assert_eq!(
        f.app.nodes(&Finder::role(Role::RadioButton)).len(),
        3,
        "the text is read once"
    );
}

#[test]
fn a_tap_reports_the_index_and_the_chosen_one_is_silent() {
    let mut f = fixture();
    f.app.tap(&find("Light"));
    assert_eq!(*f.changes.borrow(), [1]);
    f.app.tap(&find("Light"));
    f.app.tap(&find("Dark"));
    assert_eq!(
        *f.changes.borrow(),
        [1, 2],
        "the chosen one reports nothing"
    );
    f.app.frame();
    assert_eq!(f.app.nodes(&find("Dark")).len(), 1);
}

#[test]
fn arrows_move_the_focus_and_space_chooses() {
    let mut f = fixture();
    assert!(key(&mut f.app, Key::Tab), "a segment takes the focus");
    assert!(key(&mut f.app, Key::Right));
    assert!(key(&mut f.app, Key::Right));
    assert!(key(&mut f.app, Key::Char(' ')));
    assert_eq!(*f.changes.borrow(), [2]);
    assert!(key(&mut f.app, Key::Left));
    assert!(key(&mut f.app, Key::Enter));
    assert_eq!(*f.changes.borrow(), [2, 1]);
}

#[test]
fn the_segments_are_one_stop_entered_at_the_choice() {
    let mut app = TestApp::from_config(config(), move || {
        let choice = signal(2_usize);
        move |cx: &mut BuildCx| -> ElementId {
            column((
                segmented(NAMES.map(segment))
                    .selected(move || choice.get())
                    .on_change(move |i| choice.set(i))
                    .label("Theme"),
                button("After").on_tap(|| {}),
            ))
            .build(cx)
        }
    });
    let [system, light, dark] = NAMES.map(|name| app.node(&find(name)).id);
    let after = app.node(&Finder::label("After").and_role(Role::Button)).id;
    let at = |app: &mut TestApp| app.app_mut().accessibility_tree().focus;
    assert!(key(&mut app, Key::Tab));
    assert_eq!(at(&mut app), dark, "Tab enters at the chosen segment");
    assert!(key(&mut app, Key::Tab));
    assert_eq!(at(&mut app), after, "and leaves in one step");
    assert!(app.app_mut().key_event(KeyEvent::new(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        }
    )));
    assert_eq!(at(&mut app), dark, "Shift+Tab enters at the chosen one too");
    for expected in [light, system] {
        assert!(key(&mut app, Key::Left));
        assert_eq!(at(&mut app), expected);
    }
    assert!(!key(&mut app, Key::Left), "the arrows stop at the first");
    assert_eq!(at(&mut app), system);
}

#[test]
fn a_disabled_control_ignores_touch_and_keys() {
    let mut f = fixture();
    let enabled = f.enabled;
    f.app.update(|| enabled.set(false));
    f.app.frame();
    f.app.tap(&find("Light"));
    assert!(!key(&mut f.app, Key::Tab), "nothing to focus");
    assert!(!key(&mut f.app, Key::Char(' ')));
    assert_eq!(*f.changes.borrow(), []);
    assert!(f.app.node(&find("Light")).disabled);
    f.app.update(|| enabled.set(true));
    f.app.frame();
    f.app.tap(&find("Light"));
    assert_eq!(*f.changes.borrow(), [1], "enabled again");
}

#[test]
fn only_max_segments_show_and_none_is_fine() {
    let many: Vec<_> = (0..MAX_SEGMENTS + 2)
        .map(|i| segment(format!("S{i}")))
        .collect();
    let mut app = TestApp::from_config(config(), move || column((segmented(many.clone()),)));
    assert_eq!(
        app.nodes(&Finder::role(Role::RadioButton)).len(),
        MAX_SEGMENTS
    );
    let mut empty = TestApp::from_config(config(), || {
        column((segmented(Vec::<crate::Segment>::new()).label("None"),))
    });
    assert_eq!(empty.nodes(&Finder::role(Role::RadioButton)).len(), 0);
    empty.assert_at_rest();
}

// ---- targets and the look's tokens ----

/// A tap `below` dp under the middle of "Light" lands on it or misses it.
fn tap_below(f: &mut Fixture, below: f32) -> bool {
    let (x, y) = f.app.node(&find("Light")).middle_dp();
    let before = f.changes.borrow().len();
    f.app.tap_at(x, y + below);
    let hit = f.changes.borrow().len() > before;
    // Back to "System", so the next tap on "Light" is a change again.
    let choice = f.choice;
    f.app.update(|| choice.set(0));
    f.app.frame();
    hit
}

#[test]
fn a_segment_reaches_the_look_s_target_by_a_hit_outset() {
    // Soft at Touch: a 34 dp thumb in a 48 dp target, 7 dp over and under (the control sits at the top of the screen, so the checks go below).
    let mut f = fixture();
    assert!(
        tap_below(&mut f, 19.0),
        "in the track's padding under the thumb"
    );
    assert!(tap_below(&mut f, 23.0), "inside the 48 dp target");
    assert!(
        !tap_below(&mut f, 25.0),
        "outside it: {:?}",
        f.changes.borrow()
    );
    // Compact: a 24 dp thumb in a 32 dp target, 4 dp over and under.
    let mut f = fixture();
    f.app.app_mut().set_density(Density::Compact);
    f.app.frame();
    assert!(
        tap_below(&mut f, 13.5),
        "in the track's padding under the thumb"
    );
    assert!(tap_below(&mut f, 15.0), "inside the 32 dp target");
    assert!(!tap_below(&mut f, 17.0), "outside it");
}

#[test]
fn the_track_is_the_looks_height_and_grows_with_the_font() {
    let mut f = fixture();
    let track = |f: &mut Fixture| {
        let b = f.app.node(&Finder::label("Theme")).bounds_dp;
        (b.y1 - b.y0) as f32
    };
    assert_eq!(track(&mut f), 42.0, "Touch");
    f.app.app_mut().set_density(Density::Compact);
    f.app.frame();
    assert_eq!(track(&mut f), 30.0, "Compact");
    f.app.app_mut().set_font_scale(2.0);
    f.app.frame();
    assert!(track(&mut f) > 30.0, "text drives it at font scale 2");
}

#[test]
fn soft_draws_a_sunken_track_and_a_lifted_thumb() {
    for dark in [false, true] {
        let mut f = fixture();
        f.app.app_mut().set_system_dark(dark);
        f.app.settle();
        let t = default_theme(dark);
        let (c, controls) = (t.colors, t.controls.segmented);
        let scene = testing::instances(f.app.scene());
        let track = scene
            .quads
            .iter()
            .find(|q| q.fill == premul(c.segment_track))
            .expect("the track");
        assert_eq!(track.radii, [12.0 * SCALE; 4], "dark {dark}");
        assert_eq!(track.border_width, SCALE, "a 1 dp line");
        assert_eq!(track.border, premul(c.separator));
        let thumb = scene
            .quads
            .iter()
            .find(|q| q.fill == premul(c.segment_thumb))
            .expect("the thumb");
        assert_eq!(
            thumb.radii,
            [9.0 * SCALE; 4],
            "the track's radius less the inset"
        );
        assert_eq!(thumb.bounds[3], 34.0 * SCALE);
        assert_eq!(controls.thumb_inset, 3.0);
        let lift = t.levels.lift;
        let shadow = lift.shadow.expect("a lift");
        assert!(
            scene
                .shadows
                .iter()
                .any(|s| s.color == premul(shadow.color)),
            "dark {dark}"
        );
        let line = lift.line.expect("a thumb line");
        assert!(
            scene.quads.iter().any(|q| q.border_width > 0.0
                && q.border == premul(c.get(line.1))
                && q.fill != premul(c.segment_track)),
            "dark {dark}"
        );
    }
}

#[test]
fn labels_follow_the_choice_in_colour() {
    let f = fixture();
    let c = default_theme(false).colors;
    let colors = |f: &TestApp| -> Vec<[f32; 4]> {
        testing::instances(f.scene())
            .glyphs
            .iter()
            .map(|g| g.color)
            .collect()
    };
    let shown = colors(&f.app);
    assert!(shown.contains(&premul(c.on_surface)), "the chosen label");
    assert!(shown.contains(&premul(c.on_segment_track)), "the others");
    assert!(!shown.contains(&premul(c.on_surface_muted)));
}

#[test]
fn the_roles_read_in_both_themes() {
    for dark in [false, true] {
        let c = default_theme(dark).colors;
        assert!(
            contrast(c.on_segment_track, c.segment_track) >= 4.5,
            "dark {dark}"
        );
        assert!(
            contrast(c.on_surface, c.segment_thumb) >= 4.5,
            "dark {dark}"
        );
        assert_eq!(c.get(ColorRole::SegmentTrack), c.segment_track);
        assert_eq!(c.get(ColorRole::SegmentThumb), c.segment_thumb);
        assert_eq!(c.get(ColorRole::OnSegmentTrack), c.on_segment_track);
    }
}

#[test]
fn theme_font_and_bold_changes_rebuild_nothing() {
    let mut f = fixture();
    let before = f.app.scene().instance_counts();
    f.app.app_mut().set_system_dark(true);
    f.app.frame();
    assert_ne!(thumb_x(&f.app, true), None, "the dark thumb");
    f.app.app_mut().set_font_scale(2.0);
    f.app.frame();
    f.app.app_mut().set_font_weight_adjustment(300);
    f.app.frame();
    f.app.app_mut().set_density(Density::Compact);
    f.app.frame();
    f.app.update(|| set_look(SOFT));
    f.app.frame();
    assert_eq!(f.builds.get(), 1, "built once");
    let quads = framebind_render::scene::Kind::Quad.index();
    assert_eq!(
        f.app.scene().instance_counts()[quads],
        before[quads],
        "the same quads"
    );
}

// ---- items ----

#[test]
fn an_icon_is_drawn_and_an_icon_only_segment_keeps_its_name() {
    let glyphs = |items: Vec<crate::Segment>| {
        let mut app = TestApp::from_config(config(), move || column((segmented(items.clone()),)));
        app.settle();
        testing::instances(app.scene()).glyphs.len()
    };
    let plain = glyphs(vec![segment("A"), segment("B")]);
    let icon = glyphs(vec![segment("A").icon(icons::STAR), segment("B")]);
    let only = glyphs(vec![
        segment("A").icon(icons::STAR).icon_only(),
        segment("B"),
    ]);
    assert!(icon > plain, "the icon is one more: {icon} against {plain}");
    assert_eq!(only, plain, "the icon stands for the text");
    let mut app = TestApp::from_config(config(), || {
        column((segmented([
            segment("Star").icon(icons::STAR).icon_only(),
            segment("B"),
        ]),))
    });
    app.node(&find("Star"));
}

// ---- motion ----

#[test]
fn the_thumb_springs_to_the_new_choice_in_about_220_ms() {
    let mut f = fixture();
    f.app.settle();
    let start = thumb_x(&f.app, false).expect("a thumb");
    let target = f.app.node(&find("Dark")).bounds_dp.x0 as f32;
    f.app.tap(&find("Dark"));
    let (xs, ms) = play(&mut f.app, false);
    assert!(xs.len() > 5, "it slides over frames: {xs:?}");
    assert!(xs[0] > start && xs[0] < target, "it starts moving: {xs:?}");
    assert!((150.0..=320.0).contains(&ms), "settles in {ms} ms");
    let end = *xs.last().expect("frames");
    assert!(
        (end - target).abs() < 0.5,
        "ends under the segment: {end} against {target}"
    );
    f.app.assert_at_rest();
}

#[test]
fn reduce_motion_slides_in_120_ms_without_overshoot() {
    let mut f = fixture();
    f.app.app_mut().set_reduce_motion(true);
    f.app.settle();
    let target = f.app.node(&find("Dark")).bounds_dp.x0 as f32;
    f.app.tap(&find("Dark"));
    let (xs, ms) = play(&mut f.app, false);
    assert!((100.0..=150.0).contains(&ms), "takes {ms} ms");
    assert!(
        xs[0] < target - 1.0 && xs.len() > 3,
        "it slides over frames: {xs:?}"
    );
    assert!(
        xs.iter().all(|x| *x <= target + 0.01),
        "no overshoot: {xs:?}"
    );
    assert!(xs.windows(2).all(|w| w[0] <= w[1]), "one way: {xs:?}");
    assert!((xs.last().expect("frames") - target).abs() < 0.5);
}

#[test]
fn no_choice_draws_no_thumb_and_a_choice_returns_it() {
    let mut f = fixture();
    let choice = f.choice;
    f.app.update(|| choice.set(usize::MAX));
    f.app.settle();
    assert_eq!(thumb_x(&f.app, false), None);
    f.app.update(|| choice.set(1));
    f.app.settle();
    assert!(thumb_x(&f.app, false).is_some());
}

// ---- rule 11 ----

#[test]
fn a_settled_control_is_steady_and_asks_for_nothing() {
    let mut f = fixture();
    f.app.settle();
    f.app.assert_steady();
    f.app.tap(&find("Light"));
    f.app.settle();
    f.app.assert_steady();
    f.app.assert_at_rest();
    let choice = f.choice;
    f.app.update(|| choice.set(usize::MAX));
    f.app.settle();
    f.app.assert_steady();
}

/// The heap operations of the frame that follows a change of choice in Soft, where only the
/// colour changes, and of the frames of the thumb's slide. Found by running the test once (15
/// and 12 before effect and memo reruns kept their lists' room, 2026-12-17).
const CHANGE_FRAME_OPS: u64 = 12;
const SLIDE_FRAME_OPS: u64 = 2;

#[test]
fn a_change_costs_a_pinned_number_of_heap_operations() {
    let mut f = fixture();
    f.app.settle();
    f.app.tap(&find("Dark"));
    let (_, first) = heap::count(|| f.app.frame());
    assert_eq!(first, CHANGE_FRAME_OPS, "the frame of the change");
    let mut slide = Vec::new();
    loop {
        let (drawn, ops) = heap::count(|| f.app.frame());
        if !drawn {
            break;
        }
        slide.push(ops);
        assert!(slide.len() < 100, "the slide never ends");
    }
    assert!(slide.len() > 5, "{slide:?}");
    assert!(slide.iter().all(|ops| *ops == SLIDE_FRAME_OPS), "{slide:?}");
}

/// A look whose selected label is bold, as Glass's is, so a change re-shapes two labels.
fn bold_look(input: crate::LookInput) -> crate::Theme {
    let t = soft_theme(input);
    let style = t.controls.segmented.with_selected_weight(600);
    t.with_controls(t.controls.with_segmented(style))
}

/// The change frame in a look that bolds the chosen label: two labels are laid out again, which
/// allocates once for each, and the same frame after that is steady. 274 on rustybuzz 0.20.1:
/// 6 layouts and 3 shaped runs, 10 and 6 fewer operations each on harfrust with the Latin
/// fixture font (2026-12-12). 196 before each font kept its shape plans (2026-12-15): the 3 runs
/// find their plans, 77 fewer. Traced: "Dark" at 600 finds the Latin plan, and two 3-byte runs
/// with no script of their own (at 500 and 600) find the plan of no script; a Latin plan costs
/// 27 operations to build with this font (the top bar's push), so each plan of no script costs
/// 25. 119 before a run's glyphs went straight into the paragraph's list (2026-12-15): 2 fewer
/// for each of the 3 runs. 113 before effect and memo reruns kept their lists' room (2026-12-17).
const BOLD_CHANGE_FRAME_OPS: u64 = 110;

#[test]
fn a_bold_selected_label_reshapes_once_and_then_rests() {
    let mut f = fixture();
    f.app.update(|| set_look(Look::new(bold_look)));
    f.app.settle();
    f.app.tap(&find("Dark"));
    let (_, first) = heap::count(|| f.app.frame());
    assert_eq!(first, BOLD_CHANGE_FRAME_OPS, "the frame of the change");
    f.app.settle();
    f.app.assert_steady();
    f.app.assert_at_rest();
}
