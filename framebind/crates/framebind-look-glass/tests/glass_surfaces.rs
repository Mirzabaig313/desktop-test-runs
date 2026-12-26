//! The app's glass level and material on the Glass look's surfaces: each glass role's tokens move
//! with the level and the material, a drawn tab bar's tone and lens follow `Env::glass_level_override` and
//! `Env::glass_material` without a rebuild, and Reduce Transparency's frosted glass does not move.
//! On a Mac, the gallery's Home with a dialog open draws every glass surface as glass: none is past
//! one of the glass pass's bounds (`GlassLayersFull` and the others).

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Density, ElementId, Env, GlassLevel, GlassMaterial, Rgba, TextStyle, View, signal,
    testing,
};
use framebind_look_glass::{GLASS, glass_model};
use framebind_render::instances::GlassInstance;
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{
    GlassTokens, LookInput, Material, MaterialRole, Theme, column, icons, set_look, spacer, tab_bar,
};

const WIDTH_DP: f32 = 400.0;
const HEIGHT_DP: f32 = 800.0;

/// The roles the Glass look makes of glass.
const GLASS_ROLES: [MaterialRole; 4] = [
    MaterialRole::Bar,
    MaterialRole::Floating,
    MaterialRole::Sheet,
    MaterialRole::Snackbar,
];

const MATERIALS: [GlassMaterial; 3] = [
    GlassMaterial::Regular,
    GlassMaterial::Clear,
    GlassMaterial::Blur,
];

fn theme(dark: bool, material: GlassMaterial, reduce_transparency: bool) -> Theme {
    let input = LookInput::new(dark, Density::Touch, reduce_transparency, false, false);
    GLASS.theme(input.with_glass_material(material))
}

fn tokens(theme: &Theme, role: MaterialRole) -> GlassTokens {
    let Material::Glass(tokens) = theme.materials.get(role) else {
        panic!("{role:?} is glass in the Glass look");
    };
    tokens
}

#[test]
fn the_level_moves_every_glass_surface() {
    // The fitted model moves with the slider: each of the three levels draws another glass.
    for dark in [false, true] {
        for material in MATERIALS {
            let t = theme(dark, material, false);
            for role in GLASS_ROLES {
                let g = tokens(&t, role);
                let [clear, middle, tinted] =
                    [GlassLevel::CLEAR, GlassLevel::DEFAULT, GlassLevel::TINTED].map(|l| g.at(l));
                let what = format!("{role:?} {material:?} dark {dark}");
                assert!(clear != middle && middle != tinted, "{what}");
            }
        }
    }
}

#[test]
fn the_slider_runs_from_clear_to_tinted() {
    // The level's clear end is the model's slider at 0 and its tinted end the slider at 1, on every
    // surface: turned round, a level toward Tinted would show more of the page.
    for dark in [false, true] {
        for material in MATERIALS {
            let t = theme(dark, material, false);
            for role in GLASS_ROLES {
                let g = tokens(&t, role);
                for (level, slider) in [(GlassLevel::CLEAR, 0.0), (GlassLevel::TINTED, 1.0)] {
                    let drawn = g.at(level);
                    assert_eq!(
                        [drawn.small, drawn.large],
                        glass_model(dark, material, slider),
                        "{role:?} {material:?} dark {dark} slider {slider}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_material_changes_every_glass_surface() {
    for dark in [false, true] {
        let regular = theme(dark, GlassMaterial::Regular, false);
        for material in [GlassMaterial::Clear, GlassMaterial::Blur] {
            let other = theme(dark, material, false);
            for role in GLASS_ROLES {
                assert_ne!(
                    tokens(&regular, role).anchors[2],
                    tokens(&other, role).anchors[2],
                    "{role:?} {material:?} dark {dark}"
                );
            }
        }
    }
}

#[test]
fn reduce_transparency_glass_does_not_move_with_the_level() {
    for dark in [false, true] {
        for material in MATERIALS {
            let t = theme(dark, material, true);
            for role in GLASS_ROLES {
                let g = tokens(&t, role);
                assert_eq!(
                    g.at(GlassLevel::CLEAR),
                    g.at(GlassLevel::TINTED),
                    "{role:?}"
                );
            }
        }
    }
}

/// A tab bar at the bottom of a phone-sized window in the Glass look, and the app's `Env`.
fn tab_bar_app() -> (TestApp, Env) {
    let kept: Rc<Cell<Option<Env>>> = Rc::new(Cell::new(None));
    let slot = Rc::clone(&kept);
    let config = TestAppConfig {
        width_px: WIDTH_DP as u32,
        height_px: HEIGHT_DP as u32,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        set_look(GLASS);
        move |cx: &mut BuildCx| -> ElementId {
            slot.set(Some(cx.env()));
            let selected = signal(0_usize);
            let bar = tab_bar(selected)
                .tab("Home", |t| t.icon(icons::HOUSE))
                .tab("Lab", |t| t.icon(icons::FLASK_CONICAL));
            column((spacer(), bar)).build(cx)
        }
    });
    app.settle();
    let env = kept.get().expect("the root was built");
    (app, env)
}

/// The tab bar's capsule: the widest glass surface of the scene.
fn bar(app: &TestApp) -> GlassInstance {
    let glass = testing::instances(app.scene()).glass;
    let widest = glass
        .into_iter()
        .max_by(|a, b| a.bounds[2].total_cmp(&b.bounds[2]));
    widest.expect("the capsule")
}

#[test]
fn a_drawn_bar_follows_the_level_and_the_material() {
    // The drawn bar's tone follows the level (the fitted model's tone moves with the slider in
    // Regular), and its lens the material: Blur has none.
    let (mut app, env) = tab_bar_app();
    let regular = bar(&app).lens_rim;
    assert!(regular[0] > 0.0, "Regular bends: {regular:?}");
    let middle = bar(&app).tone;
    assert_ne!(middle, [0.0, 1.0, 0.0, 1.0], "the model's tone");
    for level in [GlassLevel::CLEAR, GlassLevel::TINTED] {
        app.update(|| env.glass_level_override.set(Some(level)));
        app.settle();
        assert_ne!(bar(&app).tone, middle, "{level:?}");
    }
    app.update(|| env.glass_level_override.set(None));
    for (material, bends) in [(GlassMaterial::Clear, true), (GlassMaterial::Blur, false)] {
        app.update(|| env.glass_material.set(material));
        app.settle();
        let lens = bar(&app).lens_rim;
        assert_eq!(lens[0] > 0.0, bends, "{material:?}: {lens:?}");
        assert_ne!(lens, regular, "{material:?}");
    }
}

/// The glass surfaces of a tab bar right under a line of text, secret or not: whether each draws
/// its fallback only.
fn fallbacks_under_a_text(app: &TestApp) -> Vec<bool> {
    let only = |g| {
        let text = format!("{g:?}");
        assert!(text.contains("flags: "), "the flag is printed: {text}");
        text.contains("flags: 1")
    };
    let glass = testing::instances(app.scene()).glass;
    glass.into_iter().map(only).collect()
}

fn bar_under_a_text(secret: bool) -> TestApp {
    let mut app = TestApp::from_config(TestAppConfig::default(), move || {
        set_look(GLASS);
        move |cx: &mut BuildCx| -> ElementId {
            let line = move |cx: &mut BuildCx| {
                let style = move || {
                    let style = TextStyle::new(16.0).with_sensitive(secret);
                    (style, Rgba(0, 0, 0, 255))
                };
                cx.text(|| "pin".to_owned(), style)
            };
            let selected = signal(0_usize);
            let bar = tab_bar(selected)
                .tab("Home", |t| t.icon(icons::HOUSE))
                .tab("Lab", |t| t.icon(icons::FLASK_CONICAL));
            column((spacer(), line, bar)).build(cx)
        }
    });
    app.settle();
    app
}

/// What the platform says of the window and of its blur chooses the glass and never where it may
/// be: a bar whose glass could show a secret stays its solid fallback in every state, on the way
/// there and back.
#[test]
fn no_window_or_blur_state_shows_a_secret_through_glass() {
    let states = [
        (true, true),
        (false, true),
        (true, true),
        (true, false),
        (false, false),
        (false, true),
        (true, false),
        (true, true),
    ];
    for secret in [false, true] {
        let mut app = bar_under_a_text(secret);
        for (active, available) in states {
            app.app_mut().set_window_active(active);
            app.app_mut().set_backdrop_blur_available(available);
            app.settle();
            let fallbacks = fallbacks_under_a_text(&app);
            let what = format!("secret {secret} active {active} blur {available}: {fallbacks:?}");
            if secret {
                assert!(fallbacks.iter().all(|only| *only), "{what}");
            } else {
                assert_eq!(fallbacks.iter().any(|only| !only), available, "{what}");
            }
        }
    }
}

/// The battery saver of a phone, `App::set_power_saving`, makes the glass solid, and its end brings
/// the glass back. On Android it is the one switch of the system that does: no host sends
/// `Env::backdrop_blur_available`. A solid surface is a quad, so no glass is left in the scene.
#[test]
fn power_saving_draws_solid_surfaces_until_it_ends() {
    let mut app = bar_under_a_text(false);
    let mut quads = Vec::new();
    for saving in [false, true, false] {
        app.app_mut().set_power_saving(saving);
        app.settle();
        let glass = fallbacks_under_a_text(&app);
        assert_eq!(glass.is_empty(), saving, "saving {saving}: {glass:?}");
        assert!(glass.iter().all(|only| !only), "{glass:?}");
        quads.push(testing::instances(app.scene()).quads.len());
    }
    assert!(quads[1] > quads[0], "the bar is still drawn: {quads:?}");
    assert_eq!(quads[2], quads[0]);
}

#[test]
fn a_still_bar_at_a_set_level_wants_no_frame() {
    let (mut app, env) = tab_bar_app();
    app.update(|| env.glass_level_override.set(Some(GlassLevel::TINTED)));
    app.settle();
    assert!(!app.frame(), "nothing runs at rest");
}

/// On a Mac with Metal: the gallery in the Glass look, opened from Home on the Widgets page with its
/// dialog open over the glass bars, draws as many glass surfaces as the scene holds, so none fell back for a bound of the pass.
#[cfg(target_vendor = "apple")]
#[test]
fn a_dialog_over_glass_draws_every_surface() {
    use framebind_gallery::{Layout, gallery_with_looks};
    use framebind_render::geometry::Size;
    use framebind_render::testing::metal::Renderer;
    use framebind_test::Finder;
    use framebind_test::accesskit::Role;

    let config = TestAppConfig {
        width_px: 1080,
        // Tall, so Home's list of pages is in the accessibility tree without scrolling.
        height_px: 9000,
        scale: 2.75,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, || gallery_with_looks(GLASS, GLASS, Layout::Glass));
    app.app_mut().set_density(Density::Touch);
    app.app_mut().set_reduce_motion(true);
    app.settle();
    app.tap(&Finder::label("Widgets").and_role(Role::ListItem));
    app.settle();
    app.tap(&Finder::label("Open dialog").and_role(Role::Button));
    app.settle();
    app.app_mut().repaint_all();
    app.settle();
    let surface = Size { w: 1080, h: 9000 };
    let Some(mut metal) = Renderer::new(surface).expect("a Metal renderer") else {
        return;
    };
    let scene = app.scene();
    let wanted = scene.cost(surface).glass.surfaces;
    assert!(wanted > 0, "the dialog and the bars are glass");
    let uploads = app.app_mut().text_painter_mut().take_uploads();
    let scene = app.scene();
    metal
        .draw(scene, uploads, framebind_render::color::Rgba(0, 0, 0, 255))
        .expect("the frame draws");
    assert_eq!(metal.frame_report(scene).cost.glass.surfaces, wanted);
}
