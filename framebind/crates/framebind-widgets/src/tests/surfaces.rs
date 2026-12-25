//! What a surface is drawn with: a solid fill, glass at the app's level, or an opaque glass's plain
//! fill, and what a change of the level reruns. The boxes are read with [`boxes`], so a test holds
//! with core's `glass` feature off (a quad of the fallback) and on (a glass surface).

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Density, ElementId, Env, GlassLevel, GlassMaterial, GlassModel, GlassStyle, Rgba,
    ShadowStyle, View, Visual, testing,
};
use framebind_test::TestApp;

use super::{boxes, premul};
use crate::hover::touched;
use crate::material::Surface;
use crate::{
    ColorRole, GlassTokens, Level, Look, LookInput, Material, MaterialRole, Materials, Theme,
    button, column, default_theme, icon_button, icons, set_look, show_snackbar, snackbar_host,
    text, theme_source,
};

/// The test app's pixels to the dp.
const SCALE: f32 = 2.75;
const FALLBACK: Rgba = Rgba(10, 200, 120, 255);
const OTHER_FALLBACK: Rgba = Rgba(200, 10, 120, 255);
const EDGE: (f32, Rgba) = (1.0, Rgba(1, 2, 3, 255));

/// A glass of `tint` blurred by `blur_dp`, with this module's border.
fn style(tint: u8, blur_dp: f32, fallback: Rgba) -> GlassStyle {
    let model = GlassModel::IDENTITY.with_blur_dp(blur_dp);
    GlassStyle::new(Rgba(tint, tint, tint, tint), fallback)
        .with_border(EDGE.0, EDGE.1)
        .with_model(model, model)
}

/// The five anchors of a glass: they share no tint and no blur.
fn tokens(fallback: Rgba) -> GlassTokens {
    GlassTokens::from_anchors([
        style(0, 2.0, fallback),
        style(50, 7.0, fallback),
        style(100, 12.0, fallback),
        style(150, 16.0, fallback),
        style(200, 20.0, fallback),
    ])
}

/// A look whose bar, floating control, sheet, sidebar and snackbar are glass: of one fallback for
/// the regular material and of another for the clear one.
fn glassy(input: LookInput) -> Theme {
    let fallback = match input.glass_material {
        GlassMaterial::Clear => OTHER_FALLBACK,
        _ => FALLBACK,
    };
    let glass = Material::Glass(tokens(fallback));
    let card = Material::Solid(ColorRole::Surface);
    default_theme(input.dark).with_materials(
        Materials::new(glass, glass, glass, card)
            .with_sidebar(glass)
            .with_snackbar(glass),
    )
}

const GLASSY: Look = Look::new(glassy);

/// The default look with a snackbar of the page's own surface fill.
fn surface_snackbar(input: LookInput) -> Theme {
    let surface = Material::Solid(ColorRole::Surface);
    default_theme(input.dark).with_materials(Materials::default().with_snackbar(surface))
}

const SURFACE_SNACKBAR: Look = Look::new(surface_snackbar);

#[test]
fn level_mixes_five_anchors() {
    let t = tokens(FALLBACK);
    assert_eq!(t.at(GlassLevel::CLEAR), t.anchors[0]);
    assert_eq!(t.at(GlassLevel::TINTED), t.anchors[4]);
    // Step 32 of 255 lies half way (0.502) from the first anchor to the second.
    let eighth = t.at(GlassLevel::from_fraction(32.0 / 255.0));
    let share = (32.0 / 255.0) / 0.25;
    assert_eq!(eighth, t.anchors[0].mix(t.anchors[1], share));
    assert_eq!(eighth.tint, Rgba(25, 25, 25, 25));
    assert!((eighth.small.blur_dp - 4.51).abs() < 0.01, "{eighth:?}");
    // The default level, step 128, lies just past the middle anchor.
    let middle = t.at(GlassLevel::DEFAULT).small.blur_dp;
    assert!(middle > 12.0 && middle < 12.1, "{middle}");
    let three_quarters = t.at(GlassLevel::from_fraction(0.875)).small.blur_dp;
    assert!(
        three_quarters > 17.9 && three_quarters < 18.1,
        "{three_quarters}"
    );
}

#[test]
fn tokens_of_one_style_ignore_the_level() {
    let style = tokens(FALLBACK).anchors[2];
    let t = GlassTokens::new(style);
    for level in [GlassLevel::CLEAR, GlassLevel::DEFAULT, GlassLevel::TINTED] {
        assert_eq!(t.at(level), style);
    }
}

#[test]
fn glass_material_sets_visual_glass() {
    let colors = default_theme(false).colors;
    let t = tokens(FALLBACK);
    let surface = Material::Glass(t).surface(&colors, || GlassLevel::TINTED);
    let shadow = ShadowStyle::new(1.0, 2.0, Rgba(0, 0, 0, 40));
    let plain = Level::new(9.0).with_shadow(shadow);
    let visual = plain.visual(&colors, surface);
    assert_eq!(visual.glass, Some(t.anchors[4]), "the material's own edge");
    assert_eq!((visual.background, visual.border), (None, None));
    assert_eq!((visual.radii, visual.shadow), ([9.0; 4], Some(shadow)));
    // The level's line takes the place of the material's edge, as on a solid surface.
    let lined = plain.with_line(2.0, ColorRole::Outline);
    let glass = lined.visual(&colors, surface).glass.expect("glass");
    assert_eq!(glass.border, (2.0, colors.outline));
}

#[test]
fn solid_material_keeps_its_fill() {
    let colors = default_theme(false).colors;
    let solid = Material::Solid(ColorRole::Fill);
    let surface = solid.surface(&colors, || unreachable!("a solid reads no level"));
    let visual = Level::new(4.0).visual(&colors, surface);
    assert_eq!(
        visual,
        Visual::default().background(colors.fill).radii([4.0; 4]),
    );
}

#[test]
fn opaque_glass_is_a_plain_fill() {
    // What a look gives for stronger contrast and for power saving: no blur is drawn for it.
    let colors = default_theme(false).colors;
    let blurred = GlassModel::IDENTITY.with_blur_dp(12.0);
    let solid = GlassStyle::new(FALLBACK, FALLBACK)
        .with_border(EDGE.0, EDGE.1)
        .with_model(blurred, blurred);
    let opaque = Material::Glass(GlassTokens::new(solid));
    let surface = opaque.surface(&colors, || unreachable!("an opaque glass reads no level"));
    let visual = surface.on(Visual::default(), surface.border());
    let wanted = Visual::default().background(FALLBACK).border(EDGE);
    assert_eq!(visual, wanted);
    assert_eq!(visual.glass, None);
}

/// A page of a glass bar, a floating button and plain content, the env, and how often a binding
/// that reads the theme alone ran.
fn glass_page() -> (TestApp, Env, Rc<Cell<u32>>) {
    let runs = Rc::new(Cell::new(0));
    let made: Rc<Cell<Option<Env>>> = Rc::default();
    let (counted, given) = (Rc::clone(&runs), Rc::clone(&made));
    let mut app = TestApp::new(move || {
        set_look(GLASSY);
        move |cx: &mut BuildCx| -> ElementId {
            given.set(Some(cx.env()));
            let source = theme_source(cx);
            let plain = move |cx: &mut BuildCx| {
                let e = cx.element();
                let counted = Rc::clone(&counted);
                cx.bind_visual(e, move || {
                    counted.set(counted.get() + 1);
                    Visual::default().background(source.get().colors.primary)
                });
                e
            };
            column((
                column((text("Bar"),)).material(MaterialRole::Bar),
                button("Add").floating().on_tap(|| ()),
                button("Plain").on_tap(|| ()),
                text("Words"),
                plain,
            ))
            .build(cx)
        }
    });
    app.settle();
    (app, made.take().expect("built"), runs)
}

fn set_level(app: &mut TestApp, env: Env, level: GlassLevel) {
    app.update(|| env.glass_level_override.set(Some(level)));
}

#[test]
fn level_step_reruns_no_plain_binding() {
    let (mut app, env, runs) = glass_page();
    let before = runs.get();
    set_level(&mut app, env, GlassLevel::CLEAR);
    assert!(app.frame(), "what is glass follows the level");
    app.settle();
    assert_eq!(runs.get(), before, "a binding that paints no glass");
    app.update(|| env.glass_material.set(GlassMaterial::Clear));
    app.settle();
    assert_eq!(runs.get(), before + 1, "the material is the theme's");
}

#[test]
fn level_step_asks_nothing_of_a_solid_look() {
    let (mut app, env, _) = glass_page();
    app.update(|| set_look(crate::SOFT));
    app.settle();
    for level in [GlassLevel::CLEAR, GlassLevel::TINTED] {
        set_level(&mut app, env, level);
        assert!(!app.frame(), "no frame: Soft has no glass");
    }
}

#[test]
fn material_choice_reaches_the_look() {
    let (mut app, env, _) = glass_page();
    let has = |app: &TestApp, c: Rgba| boxes(app).iter().any(|q| q.fill == premul(c));
    assert!(has(&app, FALLBACK) && !has(&app, OTHER_FALLBACK));
    app.update(|| env.glass_material.set(GlassMaterial::Clear));
    app.settle();
    assert!(has(&app, OTHER_FALLBACK) && !has(&app, FALLBACK));
}

#[test]
fn still_glass_page_wants_no_frame() {
    let (mut app, env, _) = glass_page();
    set_level(&mut app, env, GlassLevel::TINTED);
    app.settle();
    app.assert_at_rest();
}

/// A floating button and a floating icon button in `look`.
fn floating_app(look: Look) -> TestApp {
    let mut app = TestApp::new(move || {
        set_look(look);
        column((
            button("Add").floating().on_tap(|| ()),
            icon_button(icons::PLUS, "More").floating().on_tap(|| ()),
        ))
        .background(ColorRole::Background)
    });
    app.settle();
    app
}

#[test]
fn floating_buttons_are_the_floating_material() {
    for (look, fill) in [
        (GLASSY, FALLBACK),
        (crate::SOFT, default_theme(false).colors.surface),
    ] {
        let app = floating_app(look);
        let found = boxes(&app);
        let found: Vec<_> = found.iter().filter(|q| q.fill == premul(fill)).collect();
        assert_eq!(found.len(), 2, "both buttons");
        let shadows = testing::instances(app.scene()).shadows;
        assert_eq!(shadows.len(), 2, "both are lifted");
    }
}

#[test]
fn hovered_floating_button_changes() {
    for look in [GLASSY, crate::SOFT] {
        let mut app = floating_app(look);
        let before = boxes(&app);
        let place = before[0].bounds;
        let at = (place[0] + place[2] / 2.0, place[1] + place[3] / 2.0);
        app.hover(at.0 / SCALE, at.1 / SCALE);
        app.settle();
        let after = boxes(&app);
        assert_eq!(before.len(), after.len());
        let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 1, "the one under the pointer");
    }
}

/// The colour `model`'s tone gives the backdrop colour `under`, sRGB-encoded, in levels.
fn toned(model: GlassModel, under: Rgba) -> [f32; 3] {
    let c = [under.0, under.1, under.2].map(|v| f32::from(v) / 255.0);
    let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let [q0, q1, q2, s] = model.tone;
    c.map(|v| 255.0 * (q0 + q1 * y + q2 * y * y + s * (v - y)))
}

#[test]
fn a_colour_over_glass_steps_as_over_its_fallback() {
    // A tone that gives every backdrop the fallback's grey: with a colour laid over it, both sizes
    // draw what the fallback does, to a level for a grey, and as near as its luma for a colour.
    for (fallback, top, near) in [
        (246, Rgba(120, 120, 120, 80), 1.0),
        (38, Rgba(255, 255, 255, 40), 1.0),
        (38, Rgba(120, 120, 128, 82), 5.0),
        (246, Rgba(0, 0, 0, 255), 1.0),
        (246, Rgba(0, 0, 255, 51), 28.0),
    ] {
        let grey = f32::from(fallback) / 255.0;
        let mut model = GlassModel::IDENTITY;
        model.tone = [grey, 0.0, 0.0, 0.0];
        let fallback = Rgba(fallback, fallback, fallback, 255);
        let glass = GlassStyle::new(Rgba(0, 0, 0, 0), fallback).with_model(model, model);
        for strength in [0.4, 1.0] {
            let Surface::Glass(laid) = Surface::Glass(glass).overlaid(top, strength) else {
                panic!("glass stays glass");
            };
            let solid = [laid.fallback.0, laid.fallback.1, laid.fallback.2].map(f32::from);
            assert_ne!(laid.fallback, fallback);
            for size in [laid.small, laid.large] {
                let drawn = toned(size, Rgba(90, 120, 40, 255));
                let off = (0..3).map(|i| (drawn[i] - solid[i]).abs());
                let off = off.fold(0.0, f32::max);
                assert!(
                    off <= near,
                    "{top:?} at {strength}: {drawn:?} for {solid:?}"
                );
            }
        }
        for none in [0.0, -1.0, f32::NAN] {
            assert_eq!(
                Surface::Glass(glass).overlaid(top, none),
                Surface::Glass(glass),
                "at rest"
            );
        }
    }
}

#[test]
fn touched_glass_stays_see_through() {
    // Pressed or hovered, glass keeps a part of what it shows, less under a press, whether a look's
    // colours are see-through or opaque. A solid takes the look's pressed fill as it is.
    let mut c = default_theme(false).colors;
    c.fill_pressed = Rgba(209, 209, 214, 255);
    let glass = Surface::Glass(style(0, 2.0, Rgba(246, 246, 246, 255)));
    let shown = |surface: Surface| match surface {
        Surface::Glass(style) => [style.small.tone[1], style.large.tone[3]],
        Surface::Plain(..) => panic!("glass stays glass"),
    };
    for hover in [Rgba(76, 76, 90, 59), Rgba(120, 120, 128, 255)] {
        c.hover = hover;
        let hovered = shown(touched(glass, &c, false, 1.0));
        let pressed = shown(touched(glass, &c, true, 0.0));
        for (h, p) in hovered.into_iter().zip(pressed) {
            assert!(h < 0.95 && p >= 0.35 && p <= h - 0.1, "{hover:?}: {h} {p}");
        }
        let solid = Surface::fill(Some(Rgba(255, 255, 255, 255)));
        let pressed = Surface::fill(Some(c.fill_pressed));
        assert_eq!(touched(solid, &c, true, 0.0), pressed);
    }
}

#[test]
fn a_hover_shows_where_glass_draws_white() {
    // A curve that gives white 1.076, drawn as 1: the overlay steps from what is drawn, as it does on a
    // white fill, not from the part past white, which nobody sees. That part goes as the overlay comes,
    // so half way in the step is behind the fill's and there is no jump.
    let mut model = GlassModel::IDENTITY;
    model.tone = [0.124, 0.962, -0.01, 0.938];
    let white = Rgba(255, 255, 255, 255);
    let glass = GlassStyle::new(Rgba(0, 0, 0, 0), white).with_model(model, model);
    for (strength, behind) in [(0.5, 10.0), (1.0, 1.0)] {
        let laid = Surface::Glass(glass).overlaid(Rgba(76, 76, 76, 59), strength);
        let Surface::Glass(laid) = laid else {
            panic!("glass stays glass");
        };
        let (drawn, solid) = (toned(laid.small, white)[0], f32::from(laid.fallback.0));
        assert!(
            (drawn - solid).abs() <= behind && drawn < 253.0,
            "{strength}: {drawn} for {solid}"
        );
    }
}

/// A host with one snackbar shown in `look`.
fn snackbar_app(look: Look) -> TestApp {
    let mut app = TestApp::new(move || {
        set_look(look);
        snackbar_host(column((text("Page"),)).grow(1.0))
    });
    app.settle();
    app.update(|| show_snackbar("Saved"));
    app.settle();
    app
}

#[test]
fn snackbar_is_its_material_with_words_that_read_on_it() {
    let colors = default_theme(false).colors;
    for (look, fill, words) in [
        (crate::SOFT, colors.on_surface, colors.surface),
        (GLASSY, FALLBACK, colors.on_surface),
        // Only the inverse fill takes the inverse inks: the page's surface keeps the page's.
        (SURFACE_SNACKBAR, colors.surface, colors.on_surface),
    ] {
        let app = snackbar_app(look);
        let bar = boxes(&app).into_iter().rfind(|q| q.fill == premul(fill));
        let bar = bar.expect("the snackbar");
        let glyphs = testing::instances(app.scene()).glyphs;
        let on_bar = glyphs.iter().filter(|g| g.bounds[1] >= bar.bounds[1]);
        let inks: Vec<_> = on_bar.map(|g| g.color).collect();
        assert!(!inks.is_empty(), "the message");
        assert!(inks.iter().all(|ink| *ink == premul(words)), "{inks:?}");
    }
}

#[test]
fn default_snackbar_material_is_the_inverse() {
    let inverse = Material::Solid(ColorRole::OnSurface);
    assert_eq!(Materials::default().get(MaterialRole::Snackbar), inverse);
    for dark in [false, true] {
        for density in [Density::Touch, Density::Compact] {
            let input = LookInput::new(dark, density, false, false, false);
            let m = crate::SOFT.theme(input).materials;
            assert_eq!(m.get(MaterialRole::Snackbar), inverse);
        }
    }
}
