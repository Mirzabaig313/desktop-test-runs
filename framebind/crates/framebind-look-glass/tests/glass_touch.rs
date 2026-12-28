//! A floating button of the Glass look under a hover and a press.

use framebind_core::{
    Density, Env, GlassLevel, GlassMaterial, PointerEvent, PointerPhase, View, testing,
};
use framebind_look_glass::GLASS;
use framebind_render::color::Rgba;
use framebind_render::geometry::Size;
use framebind_render::instances::GlassInstance;
use framebind_render::testing::reference::{ReferenceAtlases, render_glass};
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{button, column, set_look};

use std::cell::Cell;
use std::rc::Rc;

/// Sends one touch event at the app's current time.
fn touch(app: &mut TestApp, phase: PointerPhase, (x, y): (f32, f32)) {
    let now = app.now_ns();
    app.app_mut()
        .pointer(PointerEvent::touch(phase, 0, x, y, now));
    app.settle();
}

/// In px.
const PAGE: Size = Size { w: 400, h: 200 };

/// A page with one floating button at scale 1, and the app's `Env`.
fn floating_button(dark: bool, density: Density) -> (TestApp, Env) {
    let kept: Rc<Cell<Option<Env>>> = Rc::default();
    let slot = Rc::clone(&kept);
    let config = TestAppConfig {
        width_px: PAGE.w,
        height_px: PAGE.h,
        scale: 1.0,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || {
        set_look(GLASS);
        move |cx: &mut framebind_core::BuildCx| {
            slot.set(Some(cx.env()));
            column((button("Add").floating().on_tap(|| ()),)).build(cx)
        }
    });
    app.app_mut().set_system_dark(dark);
    app.app_mut().set_density(density);
    app.settle();
    let env = kept.get().expect("the root was built");
    (app, env)
}

fn glass(app: &TestApp) -> GlassInstance {
    let glass = testing::instances(app.scene()).glass;
    assert_eq!(glass.len(), 1, "the button");
    glass[0]
}

/// The greys drawn under the button.
const GROUNDS: [u8; 3] = [0, 128, 255];

/// The level of the button's middle over each of [`GROUNDS`]. The atlases are empty, so no label
/// covers it.
fn drawn(app: &TestApp) -> [f32; 3] {
    let [x, y, w, h] = glass(app).bounds;
    let (x, y) = ((x + w / 2.0) as u32, (y + h / 2.0) as u32);
    GROUNDS.map(|grey| {
        let ground = Rgba(grey, grey, grey, 255);
        let image = render_glass(app.scene(), ground, PAGE, &ReferenceAtlases::new());
        f32::from(image.pixel(x, y)[1])
    })
}

/// The difference between a black and a white ground, seen through the glass.
fn shown(levels: [f32; 3]) -> f32 {
    levels[2] - levels[0]
}

/// The least change of a hover over the theme's page, in levels.
const HOVER_STEP: f32 = 18.0;
/// How much further a press goes than a hover, in levels.
const PRESS_PAST_HOVER: f32 = 12.0;
/// The least share of what shows at rest that shows while pressed.
const SHOWN_PRESSED: f32 = 0.45;

fn check(app: &mut TestApp, dark: bool, what: &str) {
    let rest = glass(app);
    let at = (
        rest.bounds[0] + rest.bounds[2] / 2.0,
        rest.bounds[1] + rest.bounds[3] / 2.0,
    );
    let at_rest = drawn(app);
    app.hover(at.0, at.1);
    app.settle();
    let hovered = drawn(app);
    app.hover_end();
    app.settle();
    assert_eq!(format!("{:?}", glass(app)), format!("{rest:?}"), "{what}");
    touch(app, PointerPhase::Down, at);
    let pressed = drawn(app);
    touch(app, PointerPhase::Up, at);
    assert_eq!(format!("{:?}", glass(app)), format!("{rest:?}"), "{what}");

    println!("{what}: rest {at_rest:?} hover {hovered:?} press {pressed:?}");
    // The theme's page is black in dark and white in light.
    let page = if dark { 0 } else { 2 };
    let step = |levels: [f32; 3]| (levels[page] - at_rest[page]).abs();
    let (hover, press) = (step(hovered), step(pressed));
    assert!(hover >= HOVER_STEP, "{what}: a hover of {hover}");
    assert!(
        press >= hover + PRESS_PAST_HOVER,
        "{what}: a press of {press} for a hover of {hover}"
    );
    let share = shown(pressed) / shown(at_rest);
    assert!(share >= SHOWN_PRESSED, "{what}: {share} still shows");
}

#[test]
fn hover_and_press_change_the_drawn_glass() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            for material in [GlassMaterial::Regular, GlassMaterial::Clear] {
                for step in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let level = GlassLevel::from_fraction(step);
                    let (mut app, env) = floating_button(dark, density);
                    app.update(|| env.glass_level_override.set(Some(level)));
                    app.update(|| env.glass_material.set(material));
                    app.settle();
                    let what = format!("{density:?} dark {dark} {material:?} {step}");
                    check(&mut app, dark, &what);
                }
            }
        }
    }
}
