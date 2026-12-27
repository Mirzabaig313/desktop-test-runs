//! Looks: `set_look`, `theme_source`, accents, adjust functions, and the widgets that read them.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Density, Dimension, ElementId, GlassModel, GlassStyle, LayoutStyle, Rgba, Signal,
    SystemAccent, View, signal, testing,
};
use framebind_test::{Finder, TestApp, heap};

use super::{Slot, boxes, frame_of, premul, probe};
use crate::{
    Accent, ButtonVariant, ColorRole, Controls, DEFAULT_LOOK, GlassTokens, Look, LookInput,
    Material, MaterialRole, Materials, Theme, ThemeSource, button, caption, card, column,
    default_theme, divider, icon, icon_button, icons, set_look, show_when, text, theme_source,
};

const TEST_PRIMARY: Rgba = Rgba(200, 40, 40, 255);
const GLASS_FALLBACK: Rgba = Rgba(10, 200, 120, 255);
const GLASS_BORDER: (f32, Rgba) = (1.0, Rgba(1, 2, 3, 255));
const ACCENT_LIGHT: Rgba = Rgba(0, 120, 60, 255);
const ACCENT_DARK: Rgba = Rgba(120, 240, 180, 255);
const CONTRAST_OUTLINE: Rgba = Rgba(250, 0, 250, 255);
const SAVING_SURFACE: Rgba = Rgba(0, 250, 250, 255);

/// A blur of 20 dp and a lens of 8 dp.
const MODEL: GlassModel = GlassModel::IDENTITY
    .with_blur_dp(20.0)
    .with_lens((0.5, 16.0), (0.25, 8.0));

/// Glass of white at `alpha`, with this module's border and fallback.
fn glass(alpha: u8) -> GlassTokens {
    let style = GlassStyle::new(Rgba(255, 255, 255, alpha), GLASS_FALLBACK)
        .with_border(GLASS_BORDER.0, GLASS_BORDER.1)
        .with_model(MODEL, MODEL);
    GlassTokens::new(style)
}

/// A look whose accent roles are `TEST_PRIMARY`, whose controls follow the density, whose bar is
/// glass until the user asks for less transparency, whose outline changes with stronger contrast
/// and whose surface changes with power saving.
fn test_theme(input: LookInput) -> Theme {
    let base = default_theme(input.dark);
    let compact = input.density == Density::Compact;
    let (min_target, control_height) = if compact { (24.0, 30.0) } else { (48.0, 44.0) };
    let solid =
        input.reduce_transparency || !input.has_keyboard() || !input.backdrop_blur_available;
    let bar = if solid {
        Material::Solid(ColorRole::Surface)
    } else {
        Material::Glass(glass(120))
    };
    let mut themed = base
        .with_controls(Controls::new(
            min_target,
            control_height,
            48.0,
            0.0,
            1.0,
            2.0,
            2.0,
        ))
        .with_materials(Materials::new(
            bar,
            bar,
            bar,
            Material::Solid(ColorRole::Surface),
        ));
    themed.colors = base
        .colors
        .with_role(ColorRole::Primary, TEST_PRIMARY)
        .with_role(ColorRole::PrimaryFill, TEST_PRIMARY);
    if input.increase_contrast {
        themed.colors = themed
            .colors
            .with_role(ColorRole::Outline, CONTRAST_OUTLINE)
            // The divider draws `Separator`.
            .with_role(ColorRole::Separator, CONTRAST_OUTLINE);
    }
    if input.power_saving {
        themed.colors = themed.colors.with_role(ColorRole::Surface, SAVING_SURFACE);
    }
    themed
}

const TEST_LOOK: Look = Look::new(test_theme);

fn input(dark: bool) -> LookInput {
    LookInput::new(dark, Density::Touch)
}

#[test]
fn each_ask_of_an_input_has_its_method() {
    let asks = |i: LookInput| (i.reduce_transparency, i.increase_contrast, i.power_saving);
    let plain = input(true);
    assert!(plain.dark && plain.density == Density::Touch);
    assert_eq!(asks(plain), (false, false, false));
    let solid = plain.with_reduce_transparency(true);
    assert_eq!(asks(solid), (true, false, false));
    let strong = plain.with_increase_contrast(true);
    assert_eq!(asks(strong), (false, true, false));
    let saving = plain.with_power_saving(true);
    assert_eq!(asks(saving), (false, false, true));
    assert_eq!(saving.with_power_saving(false), plain);
}

fn page() -> impl View {
    column((
        button("Filled"),
        button("Tonal").variant(ButtonVariant::Tonal),
        button("Plain").variant(ButtonVariant::Plain),
        icon_button(icons::PLUS, "Add"),
        icon(icons::STAR).color(ColorRole::Primary),
        card((text("Card"), caption("Muted"))),
        divider(),
    ))
    .background(ColorRole::Background)
}

/// Every instance array of the app's last scene, as one string.
fn dump(app: &TestApp) -> String {
    let i = testing::instances(app.scene());
    format!(
        "{:?}{:?}{:?}{:?}{:?}",
        i.shadows, i.quads, i.lines, i.glyphs, i.color_glyphs
    )
}

fn scene_quad_fills(app: &TestApp) -> Vec<[f32; 4]> {
    let quads = testing::instances(app.scene()).quads;
    quads.iter().map(|q| q.fill).collect()
}

/// An app of one "Go" button that installs `TEST_LOOK` when tapped, and the count of its builds.
fn switching_app() -> (TestApp, Rc<Cell<u32>>) {
    let builds = Rc::new(Cell::new(0));
    let b = Rc::clone(&builds);
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            column((button("Go").on_tap(|| set_look(TEST_LOOK)),))
                .background(ColorRole::Background)
                .build(cx)
        }
    });
    (app, builds)
}

#[test]
fn default_look_draws_what_theme_drew() {
    for dark in [false, true] {
        let mut plain = TestApp::new(page);
        let mut set = TestApp::new(page);
        plain.app_mut().set_system_dark(dark);
        set.app_mut().set_system_dark(dark);
        set.update(|| set_look(DEFAULT_LOOK));
        plain.settle();
        set.settle();
        assert_eq!(dump(&plain), dump(&set), "dark {dark}");
        // The page is Soft's: the colours are `default_theme(dark)`'s, not only equal to each other.
        let t = default_theme(dark);
        let c = t.colors;
        let fills = scene_quad_fills(&set);
        for (name, color) in [
            ("filled button", c.primary_fill),
            ("tonal button", c.get(t.controls.tonal_fill)),
            ("card", c.surface),
            ("divider", c.separator),
        ] {
            assert!(fills.contains(&premul(color)), "{name}, dark {dark}");
        }
    }
}

#[test]
fn look_switch_repaints_without_rebuild() {
    let (mut app, builds) = switching_app();
    assert!(scene_quad_fills(&app).contains(&premul(default_theme(false).colors.primary)));
    app.tap(&Finder::label("Go"));
    app.settle();
    let fills = scene_quad_fills(&app);
    assert!(fills.contains(&premul(TEST_PRIMARY)), "the new look's fill");
    assert!(!fills.contains(&premul(default_theme(false).colors.primary)));
    assert_eq!(builds.get(), 1, "no rebuild");
}

#[test]
fn look_set_in_a_handler_outlives_the_handler() {
    let runs = Rc::new(Cell::new(0));
    let counted = Rc::clone(&runs);
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            });
            let counted = Rc::clone(&counted);
            cx.on_tap(e, move || {
                counted.set(counted.get() + 1);
                // The only call of the app to `set_look`, and the first use of any look.
                if counted.get() == 1 {
                    set_look(TEST_LOOK);
                }
            });
            e
        }
    });
    for _ in 0..2 {
        app.tap_at(50.0, 50.0);
        app.settle();
    }
    assert_eq!(runs.get(), 2, "the handler ran twice");
    let primary = app.update(|| {
        crate::look::look_signal()
            .get_untracked()
            .theme(input(false))
            .colors
            .primary
    });
    assert_eq!(primary, TEST_PRIMARY);
}

#[test]
fn with_accent_reaches_every_accent_role() {
    let accent = Accent::new(ACCENT_LIGHT, ACCENT_DARK);
    let look = DEFAULT_LOOK.with_accent(accent);
    for (dark, color) in [(false, ACCENT_LIGHT), (true, ACCENT_DARK)] {
        let themed = look.theme(input(dark)).colors;
        let base = default_theme(dark).colors;
        assert_eq!(themed.primary, color, "primary, dark {dark}");
        assert_eq!(themed.primary_fill, color, "primary_fill, dark {dark}");
        assert_eq!(themed.focus, color, "focus, dark {dark}");
        // The label follows the accent too: black on the light dark-theme green.
        assert_eq!(themed.on_primary, crate::on_accent(color), "dark {dark}");
        let rest = [ColorRole::Surface, ColorRole::Outline];
        for role in rest {
            assert_eq!(themed.get(role), base.get(role), "{role:?}, dark {dark}");
        }
    }
}

#[test]
fn system_accent_converts_to_an_accent() {
    let accent: Accent = SystemAccent::new(ACCENT_LIGHT, ACCENT_DARK).into();
    assert_eq!(accent, Accent::new(ACCENT_LIGHT, ACCENT_DARK));
    let look = DEFAULT_LOOK.with_accent(accent);
    assert_eq!(look.theme(input(false)).colors.primary, ACCENT_LIGHT);
    assert_eq!(look.theme(input(true)).colors.primary, ACCENT_DARK);
}

fn surface_from_primary(_: LookInput, base: Theme) -> Theme {
    let mut themed = base;
    themed.colors = base
        .colors
        .with_role(ColorRole::Surface, base.colors.primary);
    themed
}

#[test]
fn adjust_receives_the_base_theme() {
    let look = DEFAULT_LOOK.with_adjust(surface_from_primary);
    let base = default_theme(false);
    let themed = look.theme(input(false));
    assert_eq!(themed.colors.surface, base.colors.primary);
    assert_eq!(themed.colors.primary, base.colors.primary);
    assert_eq!(themed.colors.outline, base.colors.outline);
    assert_eq!(themed.type_scale, base.type_scale);
    // The accent is in the base theme the adjust function sees.
    let accent = Accent::new(ACCENT_LIGHT, ACCENT_DARK);
    let both = look.with_accent(accent).theme(input(false));
    assert_eq!(both.colors.surface, ACCENT_LIGHT);
}

#[test]
#[should_panic(expected = "outside Runtime::enter")]
fn set_look_outside_a_runtime_panics() {
    set_look(DEFAULT_LOOK);
}

#[test]
fn two_apps_keep_their_own_looks() {
    let (mut plain, _) = switching_app();
    let (mut other, _) = switching_app();
    other.update(|| set_look(TEST_LOOK));
    other.settle();
    plain.app_mut().repaint_all();
    plain.settle();
    let plain_primary = premul(default_theme(false).colors.primary);
    assert!(
        scene_quad_fills(&plain).contains(&plain_primary),
        "the first app"
    );
    assert!(!scene_quad_fills(&other).contains(&plain_primary));
    assert!(
        scene_quad_fills(&other).contains(&premul(TEST_PRIMARY)),
        "the second"
    );
}

#[test]
fn density_reaches_the_theme_source() {
    let reruns = Rc::new(Cell::new(0));
    let counted = Rc::clone(&reruns);
    let slot = Slot::default();
    let button_slot = slot.clone();
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let source = theme_source(cx);
            let probe_box = cx.element();
            let counted = Rc::clone(&counted);
            cx.bind_layout(probe_box, move || {
                counted.set(counted.get() + 1);
                LayoutStyle {
                    height: Dimension::Dp(source.get().controls.control_height),
                    ..LayoutStyle::default()
                }
            });
            let go = probe(button("Go"), &button_slot).build(cx);
            let root = cx.element();
            cx.set_children(root, &[probe_box, go]);
            root
        }
    });
    app.update(|| set_look(TEST_LOOK));
    app.settle();
    assert_eq!(frame_of(app.app(), &slot).h, 44.0, "touch");
    let before = reruns.get();
    app.app_mut().set_density(Density::Compact);
    app.settle();
    assert_eq!(reruns.get(), before + 1, "one rerun for the change");
    assert_eq!(frame_of(app.app(), &slot).h, 30.0, "the button follows");
}

#[test]
fn reduce_transparency_reaches_the_look() {
    let builds = Rc::new(Cell::new(0));
    let counted = Rc::clone(&builds);
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            counted.set(counted.get() + 1);
            bar_page().build(cx)
        }
    });
    app.update(|| set_look(TEST_LOOK));
    app.settle();
    let filled = |app: &TestApp| boxes(app).iter().map(|b| b.fill).collect::<Vec<_>>();
    assert_eq!(filled(&app), [premul(GLASS_FALLBACK)], "glass");
    app.app_mut().set_reduce_transparency(true);
    app.settle();
    let surface = premul(default_theme(false).colors.surface);
    assert_eq!(filled(&app), [surface], "solid with reduced transparency");
    assert_eq!(builds.get(), 1, "no rebuild");
}

#[test]
fn window_and_blur_reach_the_look() {
    let tells: [fn(&mut framebind_core::App, bool); 3] = [
        framebind_core::App::set_window_active,
        framebind_core::App::set_window_focused,
        framebind_core::App::set_backdrop_blur_available,
    ];
    for tell in tells {
        let builds = Rc::new(Cell::new(0));
        let counted = Rc::clone(&builds);
        let mut app = TestApp::new(move || {
            move |cx: &mut BuildCx| {
                counted.set(counted.get() + 1);
                bar_page().build(cx)
            }
        });
        app.update(|| set_look(TEST_LOOK));
        let surface = default_theme(false).colors.surface;
        for (on, fill) in [
            (true, GLASS_FALLBACK),
            (false, surface),
            (true, GLASS_FALLBACK),
        ] {
            tell(app.app_mut(), on);
            app.settle();
            let filled: Vec<_> = boxes(&app).iter().map(|b| b.fill).collect();
            assert_eq!(filled, [premul(fill)], "{on}");
        }
        assert_eq!(builds.get(), 1, "no rebuild");
    }
}

#[test]
fn glass_material_fills_one_box() {
    let mut app = TestApp::new(bar_page);
    app.update(|| set_look(TEST_LOOK));
    app.settle();
    let drawn = boxes(&app);
    assert_eq!(drawn.len(), 1, "one surface, and nothing under it");
    assert_eq!(drawn[0].fill, premul(GLASS_FALLBACK));
    assert_eq!(drawn[0].border, premul(GLASS_BORDER.1));
    // The test app's scale is 2.75 pixels to the dp.
    assert_eq!(drawn[0].border_width, GLASS_BORDER.0 * 2.75);
}

#[test]
fn a_material_gives_the_fill_it_paints() {
    let colors = default_theme(false).colors;
    assert_eq!(
        Material::Solid(ColorRole::Surface).fill(&colors),
        colors.surface,
        "a solid's role"
    );
    assert_eq!(
        Material::Solid(ColorRole::Fill).fill(&colors),
        colors.fill,
        "another role"
    );
    let glass = Material::Glass(glass(40));
    assert_eq!(glass.fill(&colors), GLASS_FALLBACK, "a glass's fallback");
}

/// A bar on a page: the page's own background is the clear colour, so the bar is the one quad.
fn bar_page() -> impl View {
    column((column((text("Bar"),)).material(MaterialRole::Bar),)).background(ColorRole::Background)
}

/// A page of a button and a text, and the theme source its root made.
fn sourced_app() -> (TestApp, Rc<Cell<Option<ThemeSource>>>) {
    let slot: Rc<Cell<Option<ThemeSource>>> = Rc::default();
    let given = Rc::clone(&slot);
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            given.set(Some(theme_source(cx)));
            column((button("Go"), text("Hello"))).build(cx)
        }
    });
    (app, slot)
}

/// The heap operations of `set_look` on a page of a button and a text, warm: the theme memo's new
/// value. The look signal's write reuses its box and the bindings the memo reruns touch no heap
/// (42 before they kept their lists' room, 2026-12-17, then 4 before a set reused its box,
/// 2026-12-18; 38 before the button's hit-outset binding, which reads the theme and reruns).
const SWITCH_OPS: u64 = 2;

#[test]
fn theme_source_get_allocates_nothing() {
    let (mut app, slot) = sourced_app();
    let source = slot.get().expect("built");
    // Warm: each look is installed once, so what a rerun reuses is set up.
    for look in [TEST_LOOK, DEFAULT_LOOK, TEST_LOOK] {
        app.update(|| set_look(look));
        app.settle();
    }
    let ((), control) = heap::count(|| app.update(|| ()));
    let (themed, ops) = heap::count(|| app.update(|| source.get()));
    assert_eq!(ops, control, "a read allocates nothing of its own");
    assert_eq!(themed.colors.primary, TEST_PRIMARY);
    let ((), switch) = heap::count(|| app.update(|| set_look(DEFAULT_LOOK)));
    assert_eq!(switch, SWITCH_OPS, "the switch itself");
    let (drawn, ops) = heap::count(|| app.frame());
    assert!(drawn, "the switch draws a frame");
    assert_eq!(ops, 0, "the frame after a look switch");
    app.assert_steady();
}

#[test]
fn at_rest_with_a_look_wants_no_frame() {
    let (mut app, _) = sourced_app();
    app.update(|| set_look(TEST_LOOK));
    app.settle();
    app.assert_at_rest();
}

#[test]
fn increase_contrast_and_power_saving_reach_the_look() {
    let mut app = TestApp::new(page);
    app.update(|| set_look(TEST_LOOK));
    app.settle();
    let outline = premul(CONTRAST_OUTLINE);
    let surface = premul(SAVING_SURFACE);
    let fills = scene_quad_fills(&app);
    assert!(!fills.contains(&outline) && !fills.contains(&surface));
    app.app_mut().set_increase_contrast(true);
    app.settle();
    let fills = scene_quad_fills(&app);
    assert!(fills.contains(&outline), "the divider follows contrast");
    assert!(!fills.contains(&surface), "contrast alone leaves the card");
    app.app_mut().set_power_saving(true);
    app.settle();
    assert!(
        scene_quad_fills(&app).contains(&surface),
        "the card follows power saving"
    );
}

#[test]
fn equal_theme_after_an_env_change_reruns_nothing() {
    let reruns = Rc::new(Cell::new(0));
    let counted = Rc::clone(&reruns);
    let mut app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let source = theme_source(cx);
            let e = cx.element();
            let counted = Rc::clone(&counted);
            cx.bind_visual(e, move || {
                counted.set(counted.get() + 1);
                framebind_core::Visual::default().background(source.get().colors.primary)
            });
            e
        }
    });
    let built = reruns.get();
    // The default look ignores power saving, so its theme is equal.
    app.app_mut().set_power_saving(true);
    app.settle();
    assert_eq!(reruns.get(), built, "an equal theme reruns nothing");
    app.app_mut().set_system_dark(true);
    app.settle();
    assert_eq!(reruns.get(), built + 1, "a different theme reruns once");
}

/// The two signals that show the first and the second button.
type Flags = (Signal<bool>, Signal<bool>);

#[test]
fn first_look_read_in_a_hidden_subtree_still_follows() {
    let flags: Rc<Cell<Option<Flags>>> = Rc::default();
    let given = Rc::clone(&flags);
    let mut app = TestApp::new(move || {
        let (first, second) = (signal(true), signal(false));
        given.set(Some((first, second)));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let a = show_when(move || first.get(), || button("First")).build(cx);
            let b = show_when(move || second.get(), || button("Second")).build(cx);
            cx.set_children(root, &[a, b]);
            root
        }
    });
    let (first, second) = flags.get().expect("built");
    // The first `theme_source` of the app is the first button's, in a subtree that goes away.
    app.update(|| first.set(false));
    app.settle();
    app.update(|| second.set(true));
    app.settle();
    let primary = premul(default_theme(false).colors.primary);
    assert!(scene_quad_fills(&app).contains(&primary));
    app.update(|| set_look(TEST_LOOK));
    app.settle();
    assert!(scene_quad_fills(&app).contains(&premul(TEST_PRIMARY)));
}
