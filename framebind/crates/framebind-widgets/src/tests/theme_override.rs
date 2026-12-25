//! `theme_override`: a subtree, or one widget, under a theme adjusted from the one above it. What
//! the subtree reads and what its siblings keep, how overrides nest, how the app's look, dark mode
//! and density reach it with no rebuild, the touch-target floor under it, the component contract
//! on a themed button, where children built later and overlays look from, and what it costs.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use accesskit::Role;
use framebind_core::{
    BuildCx, Density, ElementId, Key, KeyEvent, Memo, Modifiers, Rgba, ShadowStyle, Signal, View,
    create_scope, signal, testing,
};
use framebind_test::{Finder, TestApp, heap};

use super::target_reach::{CASES, Case, GLASS_LIKE, MARGIN, SCALE, config};
use super::{Slot, frame_of, premul, probe};
use crate::look::{app_theme_memo, theme_memo};
use crate::{
    Accent, ColorRole, DEFAULT_LOOK, Look, LookInput, Navigator, SPACE, Theme, ThemeSource, button,
    column, default_theme, dialog, navigator, set_look, show_when, snackbar, snackbar_host, text,
    theme_override, theme_source, virtual_list,
};

type SourceSlot = Rc<Cell<Option<ThemeSource>>>;

/// Filled buttons in the theme's danger fill.
fn danger_fill(_: LookInput, base: Theme) -> Theme {
    let mut themed = base;
    themed.colors = base
        .colors
        .with_role(ColorRole::PrimaryFill, base.colors.danger_fill);
    themed
}

/// Filled buttons in ink: the theme's text colour, with labels in its surface colour, so they
/// differ in light and dark.
fn ink_fill(_: LookInput, base: Theme) -> Theme {
    let mut themed = base;
    themed.colors = base
        .colors
        .with_role(ColorRole::PrimaryFill, base.colors.on_surface)
        .with_role(ColorRole::OnPrimary, base.colors.surface);
    themed
}

/// The surface in the primary fill of the theme it is given.
fn surface_from_fill(_: LookInput, base: Theme) -> Theme {
    let mut themed = base;
    themed.colors = base
        .colors
        .with_role(ColorRole::Surface, base.colors.primary_fill);
    themed
}

/// The surface in the light accent of the input, when it has one.
fn surface_from_accent(input: LookInput, base: Theme) -> Theme {
    let Some(accent) = input.accent else {
        return base;
    };
    let mut themed = base;
    themed.colors = base.colors.with_role(ColorRole::Surface, accent.light);
    themed
}

/// A smallest touch target of 10 dp, under the floor of every density.
fn tiny_target(_: LookInput, base: Theme) -> Theme {
    let mut controls = base.controls;
    controls.min_target = 10.0;
    base.with_controls(controls)
}

/// A smallest touch target that is not a number.
fn nan_target(_: LookInput, base: Theme) -> Theme {
    let mut controls = base.controls;
    controls.min_target = f32::NAN;
    base.with_controls(controls)
}

fn any_input() -> LookInput {
    LookInput::new(false, Density::Touch, false, false, false)
}

/// A text that keeps, in `slot`, the theme source it was built with.
fn reader(slot: &SourceSlot) -> impl View + use<> {
    let slot = Rc::clone(slot);
    move |cx: &mut BuildCx| -> ElementId {
        slot.set(Some(theme_source(cx)));
        text("Reader").build(cx)
    }
}

/// The theme the source in `slot` gives now.
fn read(app: &mut TestApp, slot: &SourceSlot) -> Theme {
    let source = slot.get().expect("the reader was built");
    app.update(|| source.get())
}

fn fills(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

/// The app's own source (`outside`) and one under an `ink_fill` override (`inside`), with a
/// plain button and a themed one, and the count of the root's builds.
struct Themed {
    app: TestApp,
    outside: SourceSlot,
    inside: SourceSlot,
    builds: Rc<Cell<u32>>,
}

fn themed_app() -> Themed {
    let (outside, inside) = (SourceSlot::default(), SourceSlot::default());
    let builds = Rc::new(Cell::new(0));
    let (o, i, b) = (Rc::clone(&outside), Rc::clone(&inside), Rc::clone(&builds));
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            b.set(b.get() + 1);
            column((
                reader(&o),
                button("Plain"),
                theme_override(ink_fill, column((reader(&i), button("Themed")))),
            ))
            .build(cx)
        }
    });
    Themed {
        app,
        outside,
        inside,
        builds,
    }
}

impl Themed {
    fn both(&mut self) -> (Theme, Theme) {
        (
            read(&mut self.app, &self.outside),
            read(&mut self.app, &self.inside),
        )
    }
}

#[test]
fn a_themed_subtree_reads_its_theme() {
    let mut t = themed_app();
    let (outside, inside) = t.both();
    assert_eq!(inside, ink_fill(any_input(), outside));
    assert_ne!(
        inside.colors.primary_fill, outside.colors.primary_fill,
        "a fill of its own"
    );
    let drawn = fills(&t.app);
    assert!(
        drawn.contains(&premul(outside.colors.primary_fill)),
        "the plain button"
    );
    assert!(
        drawn.contains(&premul(inside.colors.primary_fill)),
        "the themed one"
    );
}

/// Siblings before and after the override, and the views around it, keep the app's theme.
#[test]
fn a_sibling_keeps_the_app_theme() {
    let slots: [SourceSlot; 4] = Default::default();
    let s = slots.clone();
    let mut app = TestApp::new(move || {
        column((
            reader(&s[0]),
            column((
                reader(&s[1]),
                theme_override(danger_fill, reader(&s[2])),
                reader(&s[3]),
            )),
        ))
    });
    let [root, before, inside, after] = slots.map(|slot| read(&mut app, &slot));
    assert_eq!(before, root, "the sibling before");
    assert_eq!(after, root, "the sibling after");
    assert_eq!(inside, danger_fill(any_input(), root), "the override's own");
}

#[test]
fn nested_overrides_compose_inner_last() {
    let slots: [SourceSlot; 3] = Default::default();
    let s = slots.clone();
    let mut app = TestApp::new(move || {
        column((
            reader(&s[0]),
            theme_override(
                danger_fill,
                column((
                    reader(&s[1]),
                    theme_override(surface_from_fill, reader(&s[2])),
                )),
            ),
        ))
    });
    let [root, outer, inner] = slots.map(|slot| read(&mut app, &slot));
    assert_eq!(outer, danger_fill(any_input(), root));
    assert_eq!(
        inner,
        surface_from_fill(any_input(), outer),
        "the inner one last"
    );
    assert_eq!(
        inner.colors.surface, root.colors.danger_fill,
        "it sees the outer one's fill"
    );
}

#[test]
fn dark_mode_reaches_a_themed_subtree_without_rebuild() {
    let mut t = themed_app();
    let (_, light) = t.both();
    t.app.app_mut().set_system_dark(true);
    t.app.settle();
    let (outside, inside) = t.both();
    assert_ne!(
        inside.colors.primary_fill, light.colors.primary_fill,
        "it follows"
    );
    assert_eq!(inside, ink_fill(any_input(), outside));
    assert!(
        fills(&t.app).contains(&premul(inside.colors.primary_fill)),
        "repainted"
    );
    assert_eq!(t.builds.get(), 1, "no rebuild");
}

#[test]
fn density_reaches_a_themed_subtree_without_rebuild() {
    let mut t = themed_app();
    let (_, touch) = t.both();
    t.app.app_mut().set_density(Density::Compact);
    t.app.settle();
    let (outside, inside) = t.both();
    assert_ne!(inside.controls, touch.controls, "it follows");
    assert_eq!(inside, ink_fill(any_input(), outside));
    assert_eq!(t.builds.get(), 1, "no rebuild");
}

#[test]
fn set_look_reaches_a_themed_subtree() {
    let mut t = themed_app();
    t.app.update(|| set_look(GLASS_LIKE));
    t.app.settle();
    let (outside, inside) = t.both();
    assert_eq!(outside.controls.control_height, 34.5, "the new look");
    assert_eq!(inside, ink_fill(any_input(), outside));
    assert_eq!(t.builds.get(), 1, "no rebuild");
}

/// The adjust function gets the input a look's own adjust function gets: with the look's accent.
#[test]
fn an_override_gets_the_looks_accent() {
    let slots: [SourceSlot; 2] = Default::default();
    let s = slots.clone();
    let mut app = TestApp::new(move || {
        column((
            reader(&s[0]),
            theme_override(surface_from_accent, reader(&s[1])),
        ))
    });
    let [root, inside] = slots.clone().map(|slot| read(&mut app, &slot));
    assert_eq!(inside, root, "no accent, no change");
    let accent = Accent::new(Rgba(0, 120, 60, 255), Rgba(120, 240, 180, 255));
    app.update(|| set_look(DEFAULT_LOOK.with_accent(accent)));
    app.settle();
    let inside = read(&mut app, &slots[1]);
    assert_eq!(inside.colors.surface, accent.light);
}

#[test]
fn the_target_floor_holds_under_an_override() {
    for (density, floor) in [(Density::Touch, 44.0), (Density::Compact, 24.0)] {
        for adjust in [tiny_target as fn(LookInput, Theme) -> Theme, nan_target] {
            let slot = SourceSlot::default();
            let s = Rc::clone(&slot);
            let mut app = TestApp::new(move || theme_override(adjust, reader(&s)));
            app.app_mut().set_density(density);
            app.settle();
            assert_eq!(
                read(&mut app, &slot).controls.min_target,
                floor,
                "{density:?}"
            );
        }
    }
    // A control 34.5 dp tall takes a tap 4.75 dp past its box, half the way to the floor of 44.
    let taps = Rc::new(Cell::new(0));
    let t = Rc::clone(&taps);
    let mut app = TestApp::from_config(config(), move || {
        let t = Rc::clone(&t);
        column((theme_override(
            tiny_target,
            button("Go").on_tap(move || t.set(t.get() + 1)),
        ),))
        .padding_xy(MARGIN, MARGIN)
    });
    app.update(|| set_look(GLASS_LIKE));
    app.settle();
    let b = app
        .node(&Finder::label("Go").and_role(Role::Button))
        .bounds_dp;
    let (x, top) = (((b.x0 + b.x1) / 2.0) as f32, b.y0 as f32);
    assert_eq!((b.y1 - b.y0) as f32, 34.5, "drawn at the control height");
    app.tap_at(x, top - 4.5);
    assert_eq!(taps.get(), 1, "a tap in the floor's reach acts");
    app.tap_at(x, top - 5.75);
    assert_eq!(taps.get(), 1, "a tap past it misses");
}

/// The contract's rules on a themed button, in each look and density: its theme's role, an
/// accessibility role and label, the keyboard, the target, dark mode and font scale with no
/// rebuild, and rest.
fn check_contract(case: &Case) {
    let (taps, builds) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (t, b) = (Rc::clone(&taps), Rc::clone(&builds));
    let mut app = TestApp::from_config(config(), move || {
        move |cx: &mut BuildCx| -> ElementId {
            b.set(b.get() + 1);
            let t = Rc::clone(&t);
            column((theme_override(
                ink_fill,
                button("Themed").on_tap(move || t.set(t.get() + 1)),
            ),))
            .padding_xy(MARGIN, MARGIN)
            .build(cx)
        }
    });
    app.update(|| set_look(case.look));
    app.app_mut().set_density(case.density);
    app.settle();
    let name = case.name;
    let input = LookInput::new(false, case.density, false, false, false);
    let fill = premul(case.look.theme(input).colors.on_surface);
    let quads = testing::instances(app.scene()).quads;
    let quad = quads
        .iter()
        .find(|q| q.fill == fill)
        .expect("the themed fill");
    assert_eq!(
        quad.bounds[3] / SCALE,
        case.height,
        "{name}: drawn in its role"
    );

    let find = Finder::label("Themed").and_role(Role::Button);
    let b = app.node(&find).bounds_dp;
    let (x, top) = (((b.x0 + b.x1) / 2.0) as f32, b.y0 as f32);
    let reach = case.reach();
    app.tap_at(x, top - (reach - 0.25).max(-1.0));
    assert_eq!(taps.get(), 1, "{name}: a tap within the target acts");
    app.tap_at(x, top - (reach + 1.0));
    assert_eq!(taps.get(), 1, "{name}: past it misses");

    let key = |app: &mut TestApp, key: Key| {
        app.app_mut()
            .key_event(KeyEvent::new(key, Modifiers::default()))
    };
    assert!(key(&mut app, Key::Tab), "{name}: Tab reaches it");
    assert!(key(&mut app, Key::Enter), "{name}: Enter takes it");
    app.settle();
    assert_eq!(taps.get(), 2, "{name}: Enter presses it");

    app.app_mut().set_system_dark(true);
    app.settle();
    let dark = LookInput::new(true, case.density, false, false, false);
    let dark_fill = premul(case.look.theme(dark).colors.on_surface);
    assert_ne!(
        dark_fill, fill,
        "{name}: the fixture tells the themes apart"
    );
    assert!(
        fills(&app).contains(&dark_fill),
        "{name}: dark mode repaints it"
    );
    app.app_mut().set_font_scale(2.0);
    app.settle();
    assert_eq!(builds.get(), 1, "{name}: no rebuild");
    app.assert_at_rest();
}

#[test]
fn a_themed_widget_meets_the_contract() {
    for case in &CASES {
        check_contract(case);
    }
}

#[test]
fn a_later_child_finds_the_override() {
    let slot = SourceSlot::default();
    let shown: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let (s, h) = (Rc::clone(&slot), Rc::clone(&shown));
    let mut app = TestApp::new(move || {
        let flag = signal(false);
        h.set(Some(flag));
        theme_override(
            danger_fill,
            show_when(move || flag.get(), move || reader(&s)),
        )
    });
    let flag = shown.get().expect("built");
    app.update(|| flag.set(true));
    app.settle();
    let root = app.update(|| {
        crate::look::look_signal()
            .get_untracked()
            .theme(any_input())
    });
    assert_eq!(read(&mut app, &slot), danger_fill(any_input(), root));
}

/// A row a list builds after a scroll takes the override around the list.
#[test]
fn a_list_row_built_later_finds_the_override() {
    const LATE_ROW: usize = 200;
    let slot = SourceSlot::default();
    let offset: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let (s, o) = (Rc::clone(&slot), Rc::clone(&offset));
    let mut app = TestApp::new(move || {
        let scrolled = signal(0.0_f32);
        o.set(Some(scrolled));
        let s = Rc::clone(&s);
        let row = move |i: usize| -> Box<dyn View> {
            if i == LATE_ROW {
                Box::new(reader(&s))
            } else {
                Box::new(text("Row"))
            }
        };
        theme_override(
            danger_fill,
            virtual_list(|| 1_000, 72.0, row).offset(scrolled),
        )
    });
    assert!(slot.get().is_none(), "not built at the top");
    let scrolled = offset.get().expect("built");
    app.update(|| scrolled.set(72.0 * LATE_ROW as f32));
    app.settle();
    let root = app.update(|| {
        crate::look::look_signal()
            .get_untracked()
            .theme(any_input())
    });
    assert_eq!(read(&mut app, &slot), danger_fill(any_input(), root));
}

/// A dialog's body looks from the dialog, so an override around the dialog reaches it.
#[test]
fn a_dialog_inside_takes_the_override() {
    let slots: [SourceSlot; 2] = Default::default();
    let s = slots.clone();
    let mut app = TestApp::new(move || {
        column((
            reader(&s[0]),
            theme_override(danger_fill, dialog(signal(true), "Title", reader(&s[1]))),
        ))
    });
    app.settle();
    let [root, body] = slots.map(|slot| read(&mut app, &slot));
    assert_eq!(body, danger_fill(any_input(), root));
}

/// A screen pushed from a themed button looks from where the navigator was built, as any
/// inherited value does: an override around the navigator reaches its screens, one around the
/// button does not.
#[test]
fn a_pushed_screen_looks_from_the_navigator() {
    let slots: [SourceSlot; 3] = Default::default();
    let s = slots.clone();
    let mut app = TestApp::new(move || {
        let around = Rc::clone(&s[0]);
        let (_, screens) = navigator(move |nav: Navigator| {
            let pushed = Rc::clone(&s[2]);
            let push = move || {
                let pushed = Rc::clone(&pushed);
                nav.push(move || reader(&pushed));
            };
            column((
                reader(&s[1]),
                theme_override(danger_fill, button("Push").on_tap(push)),
            ))
        });
        theme_override(surface_from_fill, column((reader(&around), screens)))
    });
    app.tap(&Finder::label("Push"));
    app.settle();
    let root = app_theme(&mut app);
    let [around, home, screen] = slots.map(|slot| read(&mut app, &slot));
    assert_eq!(
        around,
        surface_from_fill(any_input(), root),
        "the outer override"
    );
    assert_eq!(home, around, "the first screen");
    assert_eq!(
        screen, around,
        "where the navigator was built, not the button's"
    );
}

/// The colours of the glyphs of the app's last frame.
fn glyph_colors(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect()
}

/// A snackbar's message, which draws in `Surface`, after a tap on "Show" with the host around
/// the override (`host_outside`) or inside it.
fn snackbar_message_colors(host_outside: bool) -> (Theme, Vec<[f32; 4]>) {
    let slot = SourceSlot::default();
    let s = Rc::clone(&slot);
    let mut app = TestApp::new(move || {
        let page = move || {
            column((
                reader(&s),
                button("Show").on_tap(|| snackbar("Saved").show()),
            ))
        };
        move |cx: &mut BuildCx| -> ElementId {
            if host_outside {
                snackbar_host(theme_override(surface_from_fill, page())).build(cx)
            } else {
                theme_override(surface_from_fill, snackbar_host(page())).build(cx)
            }
        }
    });
    app.tap(&Finder::label("Show"));
    app.settle();
    (read(&mut app, &slot), glyph_colors(&app))
}

/// A snackbar shown from a themed button draws in the theme where its host was built.
#[test]
fn a_snackbar_takes_its_hosts_theme() {
    let app_surface = premul(default_theme(false).colors.surface);
    let (themed, outside) = snackbar_message_colors(true);
    let themed_surface = premul(themed.colors.surface);
    assert_ne!(
        themed_surface, app_surface,
        "the override changes the surface"
    );
    assert!(outside.contains(&app_surface), "host outside: the app's");
    assert!(
        !outside.contains(&themed_surface),
        "host outside: not the override's"
    );
    let (_, inside) = snackbar_message_colors(false);
    assert!(
        inside.contains(&themed_surface),
        "host inside: the override's"
    );
}

/// The app's own theme, from its installed look: what an override in a row or a screen adjusts.
fn app_theme(app: &mut TestApp) -> Theme {
    app.update(|| {
        crate::look::look_signal()
            .get_untracked()
            .theme(any_input())
    })
}

/// Each row of a list in its own override: a row built after a scroll reads it, and the rows
/// that scroll out leave no reactive node behind.
#[test]
fn an_override_in_each_row_survives_a_scroll() {
    const LATE_ROW: usize = 200;
    let slot = SourceSlot::default();
    let offset: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let (s, o) = (Rc::clone(&slot), Rc::clone(&offset));
    let mut app = TestApp::new(move || {
        let scrolled = signal(0.0_f32);
        o.set(Some(scrolled));
        let s = Rc::clone(&s);
        let row = move |i: usize| -> Box<dyn View> {
            if i == LATE_ROW {
                Box::new(theme_override(danger_fill, reader(&s)))
            } else {
                Box::new(theme_override(danger_fill, text("Row")))
            }
        };
        virtual_list(|| 1_000, 72.0, row).offset(scrolled)
    });
    let scrolled = offset.get().expect("built");
    let scroll_to = |app: &mut TestApp, row: usize| {
        app.update(|| scrolled.set(72.0 * row as f32));
        app.settle();
        app.counts().live_reactive_nodes
    };
    let at_top = scroll_to(&mut app, 0);
    assert!(slot.get().is_none(), "not built at the top");
    scroll_to(&mut app, LATE_ROW);
    let root = app_theme(&mut app);
    assert_eq!(read(&mut app, &slot), danger_fill(any_input(), root));
    for _ in 0..3 {
        assert_eq!(
            scroll_to(&mut app, 0),
            at_top,
            "the rows that left freed theirs"
        );
        scroll_to(&mut app, LATE_ROW);
    }
}

/// An override inside a pushed screen themes that screen while it shows, and goes with it.
#[test]
fn an_override_in_a_pushed_screen_goes_with_it() {
    let slot = SourceSlot::default();
    let handle = Rc::new(Cell::new(None::<Navigator>));
    let h = Rc::clone(&handle);
    let mut app = TestApp::new(move || {
        let (nav, screens) = navigator(|_| text("Home"));
        h.set(Some(nav));
        screens
    });
    let nav = handle.get().expect("built");
    let before = app.counts().live_reactive_nodes;
    let pushed = Rc::clone(&slot);
    app.update(|| nav.push(move || theme_override(danger_fill, reader(&pushed))));
    app.settle();
    let root = app_theme(&mut app);
    assert_eq!(
        read(&mut app, &slot),
        danger_fill(any_input(), root),
        "while shown"
    );
    assert!(app.update(|| nav.pop()), "popped");
    app.settle();
    assert_eq!(app.counts().live_reactive_nodes, before, "freed on pop");
}

thread_local! {
    /// How many times `counted_fill` ran on this test's thread.
    static ADJUST_RUNS: Cell<u32> = const { Cell::new(0) };
}

/// `danger_fill`, counting its runs in `ADJUST_RUNS`.
fn counted_fill(input: LookInput, base: Theme) -> Theme {
    ADJUST_RUNS.with(|runs| runs.set(runs.get() + 1));
    danger_fill(input, base)
}

fn adjust_runs() -> u32 {
    ADJUST_RUNS.with(Cell::get)
}

#[test]
fn adjust_runs_only_when_its_inputs_change() {
    let label = Slot::default();
    let other: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let (l, o) = (label.clone(), Rc::clone(&other));
    let mut app = TestApp::new(move || {
        let count = signal(0_u32);
        o.set(Some(count));
        column((
            theme_override(
                counted_fill,
                column((button("Themed"), probe(text("Label"), &l))),
            ),
            text(move || format!("Count {}", count.get())),
        ))
    });
    assert_eq!(adjust_runs(), 1, "once at build");
    app.settle();
    app.frames(5);
    assert_eq!(adjust_runs(), 1, "never at rest");

    let small = frame_of(app.app(), &label).h;
    app.app_mut().set_font_scale(2.0);
    app.settle();
    assert!(frame_of(app.app(), &label).h > small, "the scale arrived");
    assert_eq!(adjust_runs(), 1, "never on a font-scale change");

    let count = other.get().expect("built");
    app.update(|| count.set(1));
    app.settle();
    assert_eq!(adjust_runs(), 1, "never on an unrelated write");

    app.app_mut().set_system_dark(true);
    app.settle();
    assert_eq!(adjust_runs(), 2, "exactly once on a dark switch");
}

/// The raised level's shadow, in a red no look uses.
fn red_raised_shadow(_: LookInput, base: Theme) -> Theme {
    let mut levels = base.levels;
    levels.raised = levels
        .raised
        .with_shadow(ShadowStyle::new(6.0, 10.0, Rgba(200, 0, 0, 128)));
    base.with_levels(levels)
}

fn shadow_colors(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .shadows
        .iter()
        .map(|s| s.color)
        .collect()
}

/// `Flex::shadow` draws the raised level's shadow of the theme around it: the look's, or an
/// override's.
#[test]
fn a_flex_shadow_follows_the_look_and_override() {
    let red = premul(Rgba(200, 0, 0, 128));
    let shadowed = || column((text("Shadowed"),)).padding(SPACE.m).shadow();
    let mut app = TestApp::new(move || {
        column((shadowed(), theme_override(red_raised_shadow, shadowed()))).padding(SPACE.l)
    });
    let soft = premul(
        default_theme(false)
            .levels
            .raised
            .shadow
            .expect("Soft's")
            .color,
    );
    assert_eq!(
        shadow_colors(&app),
        [soft, red],
        "the look's, then the override's"
    );
    app.update(|| set_look(DEFAULT_LOOK.with_adjust(red_raised_shadow)));
    app.settle();
    assert_eq!(shadow_colors(&app), [red, red], "a look's");
}

#[test]
fn a_hidden_override_leaves_no_live_node() {
    let shown: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let h = Rc::clone(&shown);
    let mut app = TestApp::new(move || {
        let flag = signal(false);
        h.set(Some(flag));
        column((
            button("Plain"),
            show_when(
                move || flag.get(),
                || theme_override(danger_fill, button("Themed")),
            ),
        ))
    });
    let flag = shown.get().expect("built");
    let turn = |app: &mut TestApp, on: bool| {
        app.update(|| flag.set(on));
        app.frame();
        app.counts().live_reactive_nodes
    };
    let nodes = turn(&mut app, false);
    assert!(turn(&mut app, true) > nodes, "the override is there");
    app.app_mut().set_system_dark(true);
    app.settle();
    assert_eq!(turn(&mut app, false), nodes, "its memo and scope went");
}

#[test]
fn a_themed_subtree_at_rest_wants_no_frame() {
    let mut t = themed_app();
    t.app.assert_at_rest();
    t.app.app_mut().set_system_dark(true);
    t.app.settle();
    t.app.assert_at_rest();
    t.app.update(|| set_look(GLASS_LIKE));
    t.app.settle();
    t.app.assert_at_rest();
}

/// A lookup of the source three overrides deep, and a read of its theme once made, touch no heap.
#[test]
fn reading_a_themed_source_allocates_nothing() {
    let lookups = Rc::new(Cell::new(None));
    let slot = SourceSlot::default();
    let (l, s) = (Rc::clone(&lookups), Rc::clone(&slot));
    let mut app = TestApp::new(move || {
        theme_override(
            danger_fill,
            theme_override(
                surface_from_fill,
                theme_override(tiny_target, move |cx: &mut BuildCx| -> ElementId {
                    let (source, ops) = heap::count(|| theme_source(cx));
                    l.set(Some(ops));
                    s.set(Some(source));
                    button("Deep").build(cx)
                }),
            ),
        )
    });
    assert_eq!(lookups.get(), Some(0), "the lookup");
    let source = slot.get().expect("built");
    let ((), control) = heap::count(|| app.update(|| ()));
    let (_, ops) = heap::count(|| app.update(|| source.get()));
    assert_eq!(ops, control, "a read allocates nothing of its own");
}

/// The heap operations a look or dark-mode switch costs a page of a button and a text with no
/// override: the app memo's new value (`SWITCH_OPS` in the look tests).
const PAGE_SWITCH_OPS: u64 = 2;
/// What the same switch costs that page under one override, over the page with none: the
/// override memo's new value.
const OVERRIDE_SWITCH_OPS: u64 = 2;

/// The default look with another accent: a switch to it changes colours and no size.
const ACCENTED: Look =
    DEFAULT_LOOK.with_accent(Accent::new(Rgba(0, 120, 60, 255), Rgba(120, 240, 180, 255)));

/// A button and a text, under an `ink_fill` override when `themed`.
fn switch_page(themed: bool) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let page = column((button("Go"), text("Hello")));
        if themed {
            theme_override(ink_fill, page).build(cx)
        } else {
            page.build(cx)
        }
    }
}

/// The heap operations of `switch(app, on)` on the switch page, warm (each state taken twice
/// before), and of the frame after it.
fn switch_ops(themed: bool, switch: fn(&mut TestApp, bool)) -> (u64, u64) {
    let mut app = TestApp::new(move || switch_page(themed));
    for on in [true, false, true, false] {
        switch(&mut app, on);
        app.settle();
    }
    let ((), ops) = heap::count(|| switch(&mut app, true));
    let (drawn, frame) = heap::count(|| app.frame());
    assert!(drawn, "the switch draws a frame");
    app.assert_steady();
    (ops, frame)
}

fn switch_look(app: &mut TestApp, on: bool) {
    app.update(|| set_look(if on { ACCENTED } else { DEFAULT_LOOK }));
}

fn switch_dark(app: &mut TestApp, on: bool) {
    app.app_mut().set_system_dark(on);
}

#[test]
fn a_look_switch_costs_the_override_its_memo() {
    let plain = switch_ops(false, switch_look);
    let themed = switch_ops(true, switch_look);
    assert_eq!(plain.0, PAGE_SWITCH_OPS, "with no override");
    assert_eq!(themed.0, PAGE_SWITCH_OPS + OVERRIDE_SWITCH_OPS, "under one");
    assert_eq!((plain.1, themed.1), (0, 0), "the frame after it");
}

#[test]
fn a_dark_switch_costs_the_override_its_memo() {
    let plain = switch_ops(false, switch_dark);
    let themed = switch_ops(true, switch_dark);
    assert_eq!(plain.0, PAGE_SWITCH_OPS, "with no override");
    assert_eq!(themed.0, PAGE_SWITCH_OPS + OVERRIDE_SWITCH_OPS, "under one");
    assert_eq!((plain.1, themed.1), (0, 0), "the frame after it");
}

/// How deep the timed lookup sits, in scopes below the root's build.
const TIMED_DEPTH: u32 = 30;
/// How many lookups each timed run makes.
const TIMED_CALLS: u32 = 200_000;

/// The nanoseconds a call of `lookup` takes, on average over `TIMED_CALLS`.
fn ns_per_call(mut lookup: impl FnMut() -> Memo<Theme>) -> f64 {
    let start = Instant::now();
    for _ in 0..TIMED_CALLS {
        std::hint::black_box(lookup());
    }
    start.elapsed().as_nanos() as f64 / f64::from(TIMED_CALLS)
}

/// `theme_source`'s walk against the single lookup it replaced, for a widget `TIMED_DEPTH`
/// scopes deep: with no override (the walk goes to the root) and under one at the top. It reads
/// the clock, so it is ignored by default; run it in release with `--ignored --nocapture`.
#[test]
#[ignore = "measures time: cargo test --release -p framebind-widgets --lib theme_source_walk_time -- --ignored --nocapture"]
fn theme_source_walk_time() {
    let timed = |overridden: bool| {
        let result = Rc::new(Cell::new((0.0, 0.0)));
        let r = Rc::clone(&result);
        let deep = move |cx: &mut BuildCx| -> ElementId {
            let below =
                (0..TIMED_DEPTH).fold(create_scope(None), |above, _| create_scope(Some(above)));
            below.run(|| {
                let walk = ns_per_call(|| theme_memo(cx));
                let single = ns_per_call(|| app_theme_memo(cx));
                r.set((walk, single));
            });
            text("Deep").build(cx)
        };
        let _app = if overridden {
            TestApp::new(move || theme_override(danger_fill, deep))
        } else {
            TestApp::new(move || deep)
        };
        result.get()
    };
    let (walk, single) = timed(false);
    let (under, _) = timed(true);
    println!(
        "theme_source {TIMED_DEPTH} scopes deep: walk to the root {walk:.1} ns, \
         under an override at the top {under:.1} ns, the app's single lookup {single:.1} ns"
    );
}
