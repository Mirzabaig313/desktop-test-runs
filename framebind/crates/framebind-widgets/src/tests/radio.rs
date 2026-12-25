//! The radio group: the tree, taps and keys, the three disabled paths, the target, the ring and
//! its dot by state, and rule 11 at rest and on a change.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Action, Role, Toggled};
use framebind_core::testing;
use framebind_core::{
    BuildCx, Density, ElementId, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase, Signal,
    View, signal,
};
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig, heap};

use super::{premul, quads};
use crate::{
    ColorRole, DEFAULT_LOOK, Look, LookInput, MAX_RADIOS, RadioStyle, Theme, button, column,
    default_theme, radio, radio_group, set_look, text,
};

const SCALE: f32 = 2.0;
/// Room around the group, so a tap over the edge of a row lands on the column.
const MARGIN: f32 = 20.0;
const NAMES: [&str; 3] = ["Email", "Phone", "Post"];
const GROUP: &str = "Contact by";

/// The choice, the group's and the second radio's enabled flags of the fixture.
type Signals = (Signal<Option<usize>>, Signal<bool>, Signal<bool>);

/// The app of one group (Email, Phone, Post, named "Contact by"), its state, the indices
/// `on_change` was given and the count of its builds.
struct Fixture {
    app: TestApp,
    choice: Signal<Option<usize>>,
    enabled: Signal<bool>,
    phone_enabled: Signal<bool>,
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
    fixture_in(Some(0), DEFAULT_LOOK, config())
}

fn fixture_in(first: Option<usize>, look: Look, config: TestAppConfig) -> Fixture {
    // Room for every change a test makes, so the log's growth is not counted with the choice.
    let changes = Rc::new(RefCell::new(Vec::with_capacity(16)));
    let builds = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signals>>> = Rc::new(Cell::new(None));
    let (log, count, keep) = (changes.clone(), builds.clone(), slot.clone());
    let mut app = TestApp::from_config(config, move || {
        let (choice, enabled, phone) = (signal(first), signal(true), signal(true));
        keep.set(Some((choice, enabled, phone)));
        move |cx: &mut BuildCx| -> ElementId {
            count.set(count.get() + 1);
            let log = log.clone();
            let radios = [
                radio(NAMES[0]),
                radio(NAMES[1]).enabled(phone),
                radio(NAMES[2]),
            ];
            column((
                radio_group(radios)
                    .selected(move || choice.get())
                    .on_change(move |i| {
                        log.borrow_mut().push(i);
                        choice.set(Some(i));
                    })
                    .label(GROUP)
                    .enabled(enabled),
                button("After").on_tap(|| {}),
            ))
            .padding(MARGIN)
            .build(cx)
        }
    });
    app.update(|| set_look(look));
    app.settle();
    let (choice, enabled, phone_enabled) = slot.get().expect("built");
    Fixture {
        app,
        choice,
        enabled,
        phone_enabled,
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

fn shift_tab(app: &mut TestApp) -> bool {
    app.app_mut().key_event(KeyEvent::new(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    ))
}

fn focus(app: &mut TestApp) -> accesskit::NodeId {
    app.app_mut().accessibility_tree().focus
}

fn style_at(density: Density) -> RadioStyle {
    theme_at(false, density).controls.radio
}

fn theme_at(dark: bool, density: Density) -> Theme {
    DEFAULT_LOOK.theme(LookInput::new(dark, density, false, false, false))
}

/// The quads of a `side` dp square, top to bottom: one ring or dot per radio.
fn squares(app: &TestApp, side: f32) -> Vec<QuadInstance> {
    let mut found: Vec<_> = quads(app)
        .into_iter()
        .filter(|q| q.bounds[2..] == [side * SCALE, side * SCALE])
        .collect();
    found.sort_by(|a, b| a.bounds[1].total_cmp(&b.bounds[1]));
    found
}

/// The ring of the radio at `index`.
fn ring(app: &TestApp, density: Density, index: usize) -> QuadInstance {
    squares(app, style_at(density).size)[index]
}

fn dots(app: &TestApp, density: Density) -> Vec<QuadInstance> {
    squares(app, style_at(density).dot_size)
}

fn node_of(f: &mut Fixture, find: &Finder) -> accesskit::Node {
    let id = f.app.node(find).id;
    let tree = f.app.tree().clone();
    let (_, n) = tree.nodes.iter().find(|(i, _)| *i == id).expect("in tree");
    n.clone()
}

fn toggled(f: &mut Fixture, name: &str) -> Option<Toggled> {
    node_of(f, &find(name)).toggled()
}

fn choose(f: &mut Fixture, index: Option<usize>) {
    let choice = f.choice;
    f.app.update(|| choice.set(index));
    f.app.settle();
}

fn disable_group(f: &mut Fixture) {
    let enabled = f.enabled;
    f.app.update(|| enabled.set(false));
    f.app.settle();
}

fn disable_phone(f: &mut Fixture) {
    let phone = f.phone_enabled;
    f.app.update(|| phone.set(false));
    f.app.settle();
}

fn set_density(f: &mut Fixture, density: Density) {
    f.app.app_mut().set_density(density);
    f.app.settle();
}

/// Moves the pointer, with no button down, to `(x, y)` dp.
fn hover(f: &mut Fixture, x: f64, y: f64) {
    f.app.hover(x as f32, y as f32);
}

/// A touch of `phase` at `(x, y)` dp.
fn touch(app: &mut TestApp, phase: PointerPhase, x: f64, y: f64) {
    let now = app.now_ns();
    app.app_mut().pointer(PointerEvent::touch(
        phase,
        0,
        x as f32 * SCALE,
        y as f32 * SCALE,
        now,
    ));
}

// ---- the tree, taps and keys ----

#[test]
fn group_is_a_radio_group_with_its_count() {
    let mut f = fixture();
    let group = node_of(&mut f, &Finder::label(GROUP).and_role(Role::RadioGroup));
    assert_eq!(group.size_of_set(), Some(3), "the group holds the count");
    assert_eq!(f.app.nodes(&Finder::role(Role::RadioGroup)).len(), 1);
    assert_eq!(f.app.nodes(&Finder::role(Role::RadioButton)).len(), 3);
}

#[test]
fn radios_carry_position_and_state() {
    let mut f = fixture();
    choose(&mut f, Some(1));
    for (i, name) in NAMES.iter().enumerate() {
        let n = node_of(&mut f, &find(name));
        let want = if i == 1 {
            Toggled::True
        } else {
            Toggled::False
        };
        assert_eq!(n.toggled(), Some(want), "{name}");
        assert_eq!(n.is_selected(), None, "{name}: a radio's choice is toggled");
        assert_eq!(n.position_in_set(), Some(i), "{name}");
        assert_eq!(n.size_of_set(), None, "{name}: the group holds the count");
        assert_eq!(
            f.app.nodes(&Finder::label(name)).len(),
            1,
            "{name} read once"
        );
    }
    assert_eq!(f.app.nodes(&Finder::role(Role::Label)).len(), 0);
}

#[test]
fn the_group_is_one_stop_at_the_choice() {
    let mut f = fixture_in(Some(2), DEFAULT_LOOK, config());
    let [email, phone, post] = NAMES.map(|name| f.app.node(&find(name)).id);
    let after = f.app.node(&Finder::label("After")).id;
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(focus(&mut f.app), post, "Tab enters at the chosen radio");
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(focus(&mut f.app), after, "and leaves in one step");
    assert!(shift_tab(&mut f.app));
    assert_eq!(
        focus(&mut f.app),
        post,
        "Shift+Tab enters at the choice too"
    );
    for expected in [phone, email] {
        assert!(key(&mut f.app, Key::Up));
        assert_eq!(focus(&mut f.app), expected);
    }
    assert!(!key(&mut f.app, Key::Up), "the arrows stop at the first");
    assert_eq!(focus(&mut f.app), email);
}

#[test]
fn arrows_move_and_space_chooses() {
    let mut f = fixture();
    assert!(key(&mut f.app, Key::Tab), "a radio takes the focus");
    assert!(key(&mut f.app, Key::Down));
    assert_eq!(*f.changes.borrow(), [], "an arrow only moves the focus");
    assert!(key(&mut f.app, Key::Char(' ')));
    assert_eq!(*f.changes.borrow(), [1]);
    assert!(key(&mut f.app, Key::Right));
    assert!(key(&mut f.app, Key::Enter));
    assert_eq!(*f.changes.borrow(), [1, 2]);
    f.app.settle();
    assert_eq!(toggled(&mut f, "Post"), Some(Toggled::True));
    assert_eq!(toggled(&mut f, "Email"), Some(Toggled::False));
}

#[test]
fn a_tap_chooses_and_reports_the_index() {
    let mut f = fixture();
    f.app.tap(&find("Phone"));
    assert_eq!(*f.changes.borrow(), [1]);
    f.app.settle();
    assert_eq!(toggled(&mut f, "Phone"), Some(Toggled::True));
    assert_eq!(
        toggled(&mut f, "Email"),
        Some(Toggled::False),
        "one at most"
    );
    f.app.accessibility_click(&find("Post"));
    assert_eq!(*f.changes.borrow(), [1, 2]);
}

#[test]
fn choosing_the_chosen_reports_nothing() {
    let mut f = fixture();
    f.app.tap(&find("Email"));
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::Enter));
    assert!(key(&mut f.app, Key::Char(' ')));
    f.app.accessibility_click(&find("Email"));
    assert_eq!(*f.changes.borrow(), [], "the chosen radio reports nothing");
}

#[test]
fn no_choice_leaves_every_radio_off() {
    let mut f = fixture_in(None, DEFAULT_LOOK, config());
    for name in NAMES {
        assert_eq!(toggled(&mut f, name), Some(Toggled::False), "{name}");
    }
    assert!(dots(&f.app, Density::Touch).is_empty(), "no dot is drawn");
    let first = f.app.node(&find("Email")).id;
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(focus(&mut f.app), first, "Tab enters at the first radio");
    f.app.tap(&find("Post"));
    assert_eq!(*f.changes.borrow(), [2], "a first choice is reported");
}

#[test]
fn a_choice_past_the_end_chooses_nothing() {
    for past in [3, 99, usize::MAX] {
        let mut f = fixture_in(Some(past), DEFAULT_LOOK, config());
        for name in NAMES {
            assert_eq!(
                toggled(&mut f, name),
                Some(Toggled::False),
                "{past}: {name}"
            );
        }
        assert!(dots(&f.app, Density::Touch).is_empty(), "{past}");
        let first = f.app.node(&find("Email")).id;
        assert!(key(&mut f.app, Key::Tab));
        assert_eq!(focus(&mut f.app), first, "{past}: enters at the first");
        f.app.tap(&find("Phone"));
        assert_eq!(*f.changes.borrow(), [1], "{past}: a tap still reports");
    }
}

#[test]
fn a_disabled_radio_is_skipped_and_refuses() {
    let mut f = fixture();
    let phone = f.app.node(&find("Phone")).id;
    // Focused while enabled: the radio loses it, and refuses Enter and Space, once disabled.
    assert!(key(&mut f.app, Key::Tab));
    assert!(key(&mut f.app, Key::Down));
    assert_eq!(focus(&mut f.app), phone);
    disable_phone(&mut f);
    assert!(f.app.node(&find("Phone")).disabled);
    assert!(!key(&mut f.app, Key::Enter), "Enter is refused");
    assert!(!key(&mut f.app, Key::Char(' ')), "Space is refused");
    f.app.tap(&find("Phone"));
    assert!(
        !f.app.accessibility_action(&find("Phone"), Action::Click),
        "the screen reader's click is refused"
    );
    assert_eq!(*f.changes.borrow(), [], "no path chose it");
    // Tab enters at the chosen radio, and the arrows pass the disabled one by.
    let mut f = fixture();
    let [email, _, post] = NAMES.map(|name| f.app.node(&find(name)).id);
    disable_phone(&mut f);
    assert!(key(&mut f.app, Key::Tab));
    assert_eq!(focus(&mut f.app), email, "entered at the chosen radio");
    assert!(key(&mut f.app, Key::Down));
    assert_eq!(
        focus(&mut f.app),
        post,
        "the arrow skips the disabled radio"
    );
    assert!(key(&mut f.app, Key::Up));
    assert_eq!(focus(&mut f.app), email, "and skips it going back");
}

#[test]
fn enabling_a_radio_again_needs_no_rebuild() {
    let mut f = fixture();
    disable_phone(&mut f);
    let phone = f.phone_enabled;
    f.app.update(|| phone.set(true));
    f.app.settle();
    f.app.tap(&find("Phone"));
    assert_eq!(*f.changes.borrow(), [1]);
    assert!(!f.app.node(&find("Phone")).disabled);
    assert_eq!(f.builds.get(), 1);
}

#[test]
fn a_disabled_group_refuses_every_path() {
    let mut f = fixture();
    assert!(key(&mut f.app, Key::Tab), "focused while enabled");
    disable_group(&mut f);
    for name in NAMES {
        assert!(f.app.node(&find(name)).disabled, "{name}");
        f.app.tap(&find(name));
        assert!(
            !f.app.accessibility_action(&find(name), Action::Click),
            "{name}"
        );
    }
    assert!(!key(&mut f.app, Key::Enter));
    assert!(!key(&mut f.app, Key::Char(' ')));
    assert_eq!(*f.changes.borrow(), []);
}

#[test]
fn a_group_without_on_change_is_disabled() {
    let mut app = TestApp::from_config(config(), || {
        column((radio_group([radio("One"), radio("Two")]).selected(|| Some(0)),))
    });
    assert!(app.node(&find("One")).disabled);
    assert!(app.node(&find("Two")).disabled);
    assert!(!key(&mut app, Key::Tab), "no stop to land on");
}

#[test]
fn radios_after_the_limit_are_left_out() {
    let mut app = TestApp::from_config(
        TestAppConfig {
            height_px: 4000,
            ..config()
        },
        || {
            let radios: Vec<_> = (0..MAX_RADIOS + 3)
                .map(|i| radio(format!("Option {i}")))
                .collect();
            column((radio_group(radios).on_change(|_| {}).label("Many"),))
        },
    );
    assert_eq!(
        app.nodes(&Finder::role(Role::RadioButton)).len(),
        MAX_RADIOS
    );
    let past = format!("Option {MAX_RADIOS}");
    assert!(app.nodes(&Finder::label(&past)).is_empty());
    let group = app.node(&Finder::role(Role::RadioGroup)).id;
    let tree = app.tree().clone();
    let (_, n) = tree
        .nodes
        .iter()
        .find(|(i, _)| *i == group)
        .expect("in tree");
    assert_eq!(
        n.size_of_set(),
        Some(MAX_RADIOS),
        "the count is the shown ones"
    );
}

#[test]
fn the_label_wraps_at_font_scale_two() {
    let narrow = || TestAppConfig {
        width_px: 400,
        ..config()
    };
    let group = |label: &'static str| {
        move || column((radio_group([radio(label)]).on_change(|_| {}),)).padding(MARGIN)
    };
    let mut long = TestApp::from_config(narrow(), group("Remind me about the weekly review"));
    let mut short = TestApp::from_config(narrow(), group("Short"));
    long.app_mut().set_font_scale(2.0);
    short.app_mut().set_font_scale(2.0);
    long.settle();
    short.settle();
    let one = short.node(&find("Short")).bounds_dp;
    let b = long
        .node(&find("Remind me about the weekly review"))
        .bounds_dp;
    assert!(
        b.x1 <= 200.0 - f64::from(MARGIN),
        "inside the column: {b:?}"
    );
    assert!(
        b.y1 - b.y0 > 1.5 * (one.y1 - one.y0),
        "two lines: {b:?} against {one:?}"
    );
}

// ---- the target ----

/// A tap at `(x, y)` dp; true when it reports a choice. The choice goes back to none after.
fn tap_hits(f: &mut Fixture, x: f64, y: f64) -> bool {
    let before = f.changes.borrow().len();
    f.app.tap_at(x as f32, y as f32);
    let hit = f.changes.borrow().len() > before;
    choose(f, None);
    hit
}

#[test]
fn each_row_meets_the_target() {
    for density in [Density::Touch, Density::Compact] {
        let target = f64::from(theme_at(false, density).controls.min_target);
        let mut f = fixture_in(None, DEFAULT_LOOK, config());
        set_density(&mut f, density);
        for name in NAMES {
            let b = f.app.node(&find(name)).bounds_dp;
            assert!(b.y1 - b.y0 >= target, "{density:?} {name}: {b:?}");
            assert!(b.x1 - b.x0 >= target, "{density:?} {name}: {b:?}");
            let mid = (b.y0 + b.y1) / 2.0;
            assert!(
                tap_hits(&mut f, b.x0 + 2.0, mid),
                "{density:?} {name}: ring"
            );
            assert!(
                tap_hits(&mut f, b.x1 - 4.0, mid),
                "{density:?} {name}: label"
            );
            assert!(
                tap_hits(&mut f, b.x0 + 2.0, b.y0 + 1.0),
                "{density:?} {name}"
            );
        }
    }
}

// ---- the ring and its dot ----

#[test]
fn soft_draws_the_ring_and_the_dot() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let mut f = fixture_in(Some(1), DEFAULT_LOOK, config());
            f.app.app_mut().set_system_dark(dark);
            set_density(&mut f, density);
            let (c, s) = (theme_at(dark, density).colors, style_at(density));
            let off = ring(&f.app, density, 0);
            assert_eq!(off.fill, premul(c.surface), "{density:?} {dark}");
            assert_eq!(off.border, premul(c.get(s.border_role)));
            assert_eq!(off.border_width, s.line_width * SCALE);
            assert_eq!(off.radii, [s.size / 2.0 * SCALE; 4], "a circle");
            let on = ring(&f.app, density, 1);
            assert_eq!(on.fill, premul(c.control_accent), "{density:?} {dark}");
            assert_eq!(on.border_width, 0.0, "no line while chosen");
            let dot = dots(&f.app, density);
            assert_eq!(dot.len(), 1, "one dot, on the chosen radio");
            assert_eq!(dot[0].fill, premul(c.get(ColorRole::SwitchKnob)));
            assert_eq!(dot[0].radii, [s.dot_size / 2.0 * SCALE; 4]);
            let centre = |q: &QuadInstance| {
                (
                    q.bounds[0] + q.bounds[2] / 2.0,
                    q.bounds[1] + q.bounds[3] / 2.0,
                )
            };
            assert_eq!(centre(&dot[0]), centre(&on), "the dot is centred");
        }
    }
}

#[test]
fn the_centre_appears_at_once() {
    let mut f = fixture_in(None, DEFAULT_LOOK, config());
    f.app.tap(&find("Post"));
    assert!(f.app.frame(), "the choice draws");
    assert_eq!(dots(&f.app, Density::Touch).len(), 1, "in its first frame");
    assert!(!f.app.frame(), "and nothing animates after it");
}

#[test]
fn a_pressed_ring_takes_the_pressed_fills() {
    let mut f = fixture();
    let c = default_theme(false).colors;
    let b = f.app.node(&find("Phone")).bounds_dp;
    let (x, y) = (b.x0 + 4.0, (b.y0 + b.y1) / 2.0);
    touch(&mut f.app, PointerPhase::Down, x, y);
    f.app.settle();
    assert_eq!(ring(&f.app, Density::Touch, 1).fill, premul(c.fill_pressed));
    touch(&mut f.app, PointerPhase::Cancel, x, y);
    f.app.settle();
    let b = f.app.node(&find("Email")).bounds_dp;
    touch(
        &mut f.app,
        PointerPhase::Down,
        b.x0 + 4.0,
        (b.y0 + b.y1) / 2.0,
    );
    f.app.settle();
    assert_eq!(
        ring(&f.app, Density::Touch, 0).fill,
        premul(c.primary_pressed),
        "the chosen one"
    );
}

#[test]
fn a_ring_without_input_shows_no_press() {
    // A group without `on_change`, and a group that is disabled, both draw at rest under a touch.
    let mut app = TestApp::from_config(config(), || {
        column((radio_group([radio("Alone")]).selected(|| None),)).padding(MARGIN)
    });
    let rest = squares(&app, style_at(Density::Touch).size)[0].fill;
    let b = app.node(&find("Alone")).bounds_dp;
    touch(
        &mut app,
        PointerPhase::Down,
        b.x0 + 4.0,
        (b.y0 + b.y1) / 2.0,
    );
    app.settle();
    assert_eq!(squares(&app, style_at(Density::Touch).size)[0].fill, rest);
    let mut f = fixture();
    disable_group(&mut f);
    let rest = ring(&f.app, Density::Touch, 1).fill;
    let b = f.app.node(&find("Phone")).bounds_dp;
    touch(
        &mut f.app,
        PointerPhase::Down,
        b.x0 + 4.0,
        (b.y0 + b.y1) / 2.0,
    );
    f.app.settle();
    assert_eq!(
        ring(&f.app, Density::Touch, 1).fill,
        rest,
        "a disabled group"
    );
}

#[test]
fn a_hovered_ring_draws_the_hover_border() {
    let mut f = fixture();
    let c = default_theme(false).colors;
    let b = f.app.node(&find("Phone")).bounds_dp;
    hover(&mut f, b.x1 - 4.0, (b.y0 + b.y1) / 2.0);
    f.app.settle();
    let hovered = ring(&f.app, Density::Touch, 1);
    assert_eq!(hovered.border, premul(c.on_surface), "the border");
    assert_eq!(hovered.fill, premul(c.hover), "the fill");
    let chosen = ring(&f.app, Density::Touch, 0);
    assert_eq!(
        chosen.fill,
        premul(c.control_accent),
        "a chosen ring keeps it"
    );
    f.app.hover_end();
    f.app.settle();
    let rest = ring(&f.app, Density::Touch, 1);
    assert_eq!(
        (rest.border, rest.fill),
        (premul(c.field_border), premul(c.surface))
    );
}

#[test]
fn a_disabled_radio_draws_no_hover() {
    let mut f = fixture();
    disable_phone(&mut f);
    let rest = ring(&f.app, Density::Touch, 1);
    let b = f.app.node(&find("Phone")).bounds_dp;
    hover(&mut f, b.x1 - 4.0, (b.y0 + b.y1) / 2.0);
    f.app.settle();
    let hovered = ring(&f.app, Density::Touch, 1);
    assert_eq!((hovered.fill, hovered.border), (rest.fill, rest.border));
    f.app.hover_end();
    assert_a_disabled_group_draws_no_hover(&mut f);
}

/// Disables the group; its radios draw no hover either.
fn assert_a_disabled_group_draws_no_hover(f: &mut Fixture) {
    disable_group(f);
    let rest = ring(&f.app, Density::Touch, 2);
    let b = f.app.node(&find("Post")).bounds_dp;
    hover(f, b.x1 - 4.0, (b.y0 + b.y1) / 2.0);
    f.app.settle();
    let hovered = ring(&f.app, Density::Touch, 2);
    assert_eq!((hovered.fill, hovered.border), (rest.fill, rest.border));
}

#[test]
fn a_disabled_radio_is_drawn_at_45_percent() {
    let mut f = fixture();
    assert_eq!(ring(&f.app, Density::Touch, 1).border[3], 1.0);
    disable_phone(&mut f);
    let alpha = ring(&f.app, Density::Touch, 1).border[3];
    assert!((alpha - 0.45).abs() < 0.01, "{alpha}");
    assert_eq!(ring(&f.app, Density::Touch, 2).border[3], 1.0, "only it");
    disable_group(&mut f);
    let alpha = ring(&f.app, Density::Touch, 2).border[3];
    assert!((alpha - 0.45).abs() < 0.01, "the group: {alpha}");
}

#[test]
fn the_focused_row_draws_the_look_ring() {
    let mut f = fixture();
    let (c, k) = (default_theme(false).colors, default_theme(false).controls);
    let rings = |f: &Fixture| -> Vec<QuadInstance> {
        quads(&f.app)
            .into_iter()
            .filter(|q| q.fill[3] == 0.0 && q.border == premul(c.focus))
            .collect()
    };
    assert!(rings(&f).is_empty(), "no ring before key input");
    assert!(key(&mut f.app, Key::Tab));
    f.app.settle();
    let around = rings(&f);
    assert_eq!(around.len(), 1, "a Tab shows one");
    assert_eq!(around[0].border_width, k.focus_ring_width * SCALE);
    let first = ring(&f.app, Density::Touch, 0).bounds;
    let r = around[0].bounds;
    assert!(
        r[0] < first[0] && r[0] + r[2] > first[0] + first[2],
        "around the row: {r:?} around {first:?}"
    );
}

// ---- rule 11 ----

#[test]
fn radio_group_at_rest_wants_no_frame() {
    let mut f = fixture();
    f.app.assert_steady();
    f.app.assert_at_rest();
    f.app.tap(&find("Phone"));
    assert!(f.app.frame(), "the change is drawn");
    assert!(!f.app.frame(), "and nothing animates after it");
    f.app.assert_steady();
    f.app.assert_at_rest();
}

#[test]
fn a_choice_change_reruns_two_rows_only() {
    // Each row's label is read when its own semantics run; only the row that loses the choice
    // and the one that gains it run them again.
    let reads: Rc<Vec<Cell<u32>>> = Rc::new((0..5).map(|_| Cell::new(0)).collect());
    let keep: Rc<Cell<Option<Signal<Option<usize>>>>> = Rc::new(Cell::new(None));
    let (counted, slot) = (reads.clone(), keep.clone());
    let mut app = TestApp::from_config(config(), move || {
        move |cx: &mut BuildCx| -> ElementId {
            let choice = signal(Some(0_usize));
            slot.set(Some(choice));
            let radios: Vec<_> = (0..5)
                .map(|i| {
                    let counted = counted.clone();
                    radio(move || {
                        counted[i].set(counted[i].get() + 1);
                        format!("Row {i}")
                    })
                })
                .collect();
            column((radio_group(radios)
                .selected(move || choice.get())
                .on_change(move |i| choice.set(Some(i))),))
            .build(cx)
        }
    });
    app.settle();
    app.tree();
    let choice = keep.get().expect("built");
    let before: Vec<u32> = reads.iter().map(Cell::get).collect();
    app.update(|| choice.set(Some(1)));
    app.settle();
    app.tree();
    let reran: Vec<bool> = reads
        .iter()
        .zip(&before)
        .map(|(now, was)| now.get() > *was)
        .collect();
    assert_eq!(reran, [true, true, false, false, false]);
}

/// The heap operations of a press and a release that move the choice from one radio to another,
/// and of the frame that draws the change. The event is the signal writes and the bindings they
/// rerun: the group's memo, and the two rows whose choice changed. A change of the group's memo
/// also reruns every row's `chosen` memo, which stops at the two that changed; each rerun
/// boxes a new value in core, so the count grows with the number of radios. The pin covers the
/// fixture's 3. The frame makes none: the dot canvases of the changed rows repaint and keep
/// their read lists, and so does a first choice, with only one row changing
/// (`the_first_choice_repaints_one_dot`). Found by running the test once. 109 before a ring read
/// its hover strength only while it is empty, then 108, 2 and 1 before effect and memo reruns
/// kept their lists' room (2026-12-17; a repainted dot canvas made 1, its read list dropped by
/// the canvas's rerun and grown again by its paint).
const CHOICE_EVENT_OPS: u64 = 20;
const CHOICE_FRAME_OPS: u64 = 0;
const FIRST_CHOICE_FRAME_OPS: u64 = 0;

#[test]
fn a_choice_costs_its_pinned_count() {
    let mut f = fixture_in(None, DEFAULT_LOOK, config());
    let bounds = |f: &mut Fixture, name: &str| {
        let b = f.app.node(&find(name)).bounds_dp;
        (b.x0 + 4.0, (b.y0 + b.y1) / 2.0)
    };
    let [phone, post] = ["Phone", "Post"].map(|name| bounds(&mut f, name));
    // One choice there and back first: the first press grows the app's kept lists once.
    for name in ["Phone", "Post", "Phone"] {
        f.app.tap(&find(name));
        f.app.settle();
    }
    f.changes.borrow_mut().clear();
    for (want, (x, y)) in [(2, post), (1, phone), (2, post)] {
        let ((), ops) = heap::count(|| {
            touch(&mut f.app, PointerPhase::Down, x, y);
            touch(&mut f.app, PointerPhase::Up, x, y);
        });
        assert_eq!(f.changes.borrow().last(), Some(&want));
        assert_eq!(ops, CHOICE_EVENT_OPS, "the press and the release");
        let (drawn, ops) = heap::count(|| f.app.frame());
        assert!(drawn);
        assert_eq!(ops, CHOICE_FRAME_OPS, "the frame of the choice");
        assert!(!f.app.frame(), "no motion after it");
    }
}

#[test]
fn the_first_choice_repaints_one_dot() {
    let mut f = fixture_in(None, DEFAULT_LOOK, config());
    // One choice there and back first: the first press grows the app's kept lists once.
    for name in ["Phone", "Post"] {
        f.app.tap(&find(name));
        f.app.settle();
    }
    choose(&mut f, None);
    f.app.tap(&find("Phone"));
    let (drawn, ops) = heap::count(|| f.app.frame());
    assert!(drawn);
    assert_eq!(ops, FIRST_CHOICE_FRAME_OPS, "one dot repaints");
}

#[test]
fn pointer_move_on_a_radio_allocates_nothing() {
    let mut f = fixture();
    let b = f.app.node(&find("Phone")).bounds_dp;
    let mid = (b.y0 + b.y1) / 2.0;
    hover(&mut f, b.x0 + 4.0, mid);
    f.app.settle();
    for step in 1..=4 {
        let ((), ops) = heap::count(|| {
            hover(&mut f, b.x0 + 4.0 + f64::from(step) * 6.0, mid);
            while f.app.frame() {}
        });
        assert_eq!(ops, 0, "move {step}");
    }
    f.app.assert_at_rest();
}

#[test]
fn dark_mode_repaints_without_rebuild() {
    let mut f = fixture();
    let elements = f.app.counts().live_elements;
    let surface = |dark: bool| premul(default_theme(dark).colors.surface);
    assert_eq!(ring(&f.app, Density::Touch, 1).fill, surface(false));
    f.app.app_mut().set_system_dark(true);
    f.app.settle();
    assert_eq!(ring(&f.app, Density::Touch, 1).fill, surface(true));
    // The dot canvas's tracker takes one node at its first repaint after a change; every change
    // after it takes none.
    let nodes = f.app.counts().live_reactive_nodes;
    set_density(&mut f, Density::Compact);
    f.app.app_mut().set_system_dark(false);
    set_density(&mut f, Density::Touch);
    assert_eq!(ring(&f.app, Density::Touch, 1).fill, surface(false));
    let after = f.app.counts();
    assert_eq!(after.live_reactive_nodes, nodes, "no node made");
    assert_eq!(after.live_elements, elements, "no element made");
    assert_eq!(f.builds.get(), 1, "built once");
}

#[test]
fn font_scale_and_bold_follow_without_rebuild() {
    // At `Compact`, where the smallest target does not hold a doubled row up.
    let mut f = fixture();
    set_density(&mut f, Density::Compact);
    let height = |f: &mut Fixture| {
        let b = f.app.node(&find("Email")).bounds_dp;
        b.y1 - b.y0
    };
    let plain = height(&mut f);
    let regular: Vec<_> = testing::instances(f.app.scene())
        .glyphs
        .iter()
        .map(|g| g.uv)
        .collect();
    f.app.app_mut().set_font_scale(2.0);
    f.app.settle();
    assert!(height(&mut f) > plain, "the row grows with its text");
    f.app.app_mut().set_font_weight_adjustment(300);
    f.app.settle();
    let bold: Vec<_> = testing::instances(f.app.scene())
        .glyphs
        .iter()
        .map(|g| g.uv)
        .collect();
    assert_ne!(regular, bold, "bold glyphs");
    assert_eq!(f.builds.get(), 1);
}

/// Inside a merged card the group keeps its node, its name and its count, with its radios
/// below it, and its name stays out of the card's.
#[test]
fn a_group_in_a_merged_card_keeps_its_count() {
    let mut app = TestApp::from_config(config(), || {
        move |cx: &mut BuildCx| -> ElementId {
            let card = cx.element();
            let title = text("Notifications").build(cx);
            let radios = [radio(NAMES[0]), radio(NAMES[1]), radio(NAMES[2])];
            let group = radio_group(radios).label(GROUP).build(cx);
            cx.set_children(card, &[title, group]);
            cx.set_merge_semantics(card, true);
            card
        }
    });
    app.settle();
    let card = app.node(&Finder::role(Role::Group));
    assert_eq!(card.label.as_deref(), Some("Notifications"));
    let group = app.node(&Finder::label(GROUP).and_role(Role::RadioGroup));
    let tree = app.tree().clone();
    let node = |id| {
        &tree
            .nodes
            .iter()
            .find(|(i, _)| *i == id)
            .expect("in tree")
            .1
    };
    assert_eq!(node(group.id).size_of_set(), Some(3));
    assert_eq!(node(card.id).children(), [group.id]);
    for name in NAMES {
        let radio = app.node(&find(name));
        assert!(
            !node(card.id).children().contains(&radio.id),
            "{name} is the group's"
        );
    }
}
