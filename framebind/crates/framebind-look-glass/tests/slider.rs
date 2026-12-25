//! The slider in the Glass look: a white thumb with a shadow on the `SwitchOff` track, 34 dp tall
//! with a 28 dp thumb at `Touch` (`UISlider` on the iPad idiom) and 16 dp tall with a 20 x 16
//! capsule at `Compact` (the Mac's), each reached over the look's smallest target.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{Density, PointerEvent, PointerPhase, Rgba, signal, testing};
use framebind_look_glass::GLASS;
use framebind_render::color::to_linear_premul;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::{ColorRole, LookInput, Theme, column, set_look, slider};

const SCALE: f32 = 2.0;
const NAME: &str = "Volume";

fn theme(dark: bool, density: Density) -> Theme {
    GLASS.theme(LookInput::new(dark, density, false, false, false))
}

fn premul(c: Rgba) -> [f32; 4] {
    to_linear_premul(c)
}

/// A slider at 0.5 in a column in the Glass look at `density`, in the dark theme when `dark`,
/// with the values its `on_change` was given.
fn app(dark: bool, density: Density) -> (TestApp, Rc<RefCell<Vec<f32>>>) {
    let changes: Rc<RefCell<Vec<f32>>> = Rc::default();
    let log = changes.clone();
    let mut app = TestApp::from_config(
        TestAppConfig {
            width_px: 800,
            height_px: 1600,
            scale: SCALE,
            ..TestAppConfig::default()
        },
        move || {
            let value = signal(0.5_f32);
            column(
                (slider(NAME).value(move || value.get()).on_change(move |v| {
                    log.borrow_mut().push(v);
                    value.set(v);
                }),),
            )
            .padding(40.0)
        },
    );
    app.update(|| set_look(GLASS));
    app.app_mut().set_density(density);
    app.app_mut().set_system_dark(dark);
    app.settle();
    (app, changes)
}

#[test]
fn glass_draws_the_white_thumb() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let (app, _) = app(dark, density);
            let t = theme(dark, density);
            let s = t.controls.slider;
            let quads = testing::instances(app.scene()).quads;
            let knob = premul(t.colors.get(ColorRole::SwitchKnob));
            let thumb = quads
                .iter()
                .find(|q| q.fill == knob && q.bounds[3] == s.thumb_height * SCALE)
                .expect("the white thumb");
            assert_eq!(thumb.bounds[2], s.thumb_width * SCALE, "{density:?} {dark}");
            assert_eq!(thumb.radii, [s.thumb_height / 2.0 * SCALE; 4], "round ends");
            let track = premul(t.colors.get(ColorRole::SwitchOff));
            assert!(
                quads
                    .iter()
                    .any(|q| q.fill == track && q.bounds[3] == s.track_height * SCALE),
                "{density:?} {dark}: the track past the thumb"
            );
            assert_eq!(app.scene().shadow_instances().len(), 1, "the knob's shadow");
        }
    }
    let (touch, compact) = (
        theme(false, Density::Touch).controls.slider,
        theme(false, Density::Compact).controls.slider,
    );
    assert_eq!(
        (touch.thumb_width, touch.thumb_height, touch.height),
        (28.0, 28.0, 34.0)
    );
    assert_eq!(
        (compact.thumb_width, compact.thumb_height, compact.height),
        (20.0, 16.0, 16.0)
    );
}

/// Whether `[x, y, w, h]` lies inside `clip`, within a hundredth of a pixel.
fn is_inside(b: [f32; 4], clip: [f32; 4]) -> bool {
    b[0] >= clip[0] - 0.01
        && b[1] >= clip[1] - 0.01
        && b[0] + b[2] <= clip[0] + clip[2] + 0.01
        && b[1] + b[3] <= clip[1] + clip[3] + 0.01
}

/// Asserts that no clip cuts the slider's quads or the knob's shadow. The scene ends a shadow's
/// clip where the shadow fades out, the same distance past each side, so a clip that is nearer on
/// one side than on another is a canvas cutting it.
fn assert_nothing_is_cut(app: &TestApp, what: &str) {
    for q in testing::instances(app.scene()).quads {
        assert!(
            is_inside(q.bounds, q.clip),
            "{what}: {:?} by {:?}",
            q.bounds,
            q.clip
        );
    }
    let shadows: Vec<_> = app.scene().shadow_instances().collect();
    assert_eq!(shadows.len(), 1, "{what}: the shadow");
    let ([x, y, w, h], clip) = (shadows[0].bounds, shadows[0].clip);
    let past = [
        x - clip[0],
        y - clip[1],
        clip[0] + clip[2] - (x + w),
        clip[1] + clip[3] - (y + h),
    ];
    let least = 1.5 * shadows[0].blur;
    assert!(
        past.iter()
            .all(|p| (p - past[0]).abs() < 0.05 && *p > least),
        "{what}: the shadow shows {past:?} px past its sides"
    );
}

#[test]
fn nothing_the_glass_slider_draws_is_cut() {
    for density in [Density::Touch, Density::Compact] {
        for (end, dark) in [(false, false), (true, true)] {
            let what = format!("{density:?}, at the end: {end}");
            let (mut app, _) = app(dark, density);
            let b = app.node(&Finder::label(NAME)).bounds_dp;
            let half = theme(dark, density).controls.slider.thumb_width / 2.0;
            let x = if end {
                b.x1 as f32 - half
            } else {
                b.x0 as f32 + half
            };
            let y = ((b.y0 + b.y1) / 2.0) as f32;
            app.tap_at(x, y);
            app.settle();
            let s = app
                .scene()
                .shadow_instances()
                .next()
                .expect("a shadow")
                .bounds;
            let middle = s[0] + s[2] / 2.0;
            assert!((middle - x * SCALE).abs() < 0.01, "{what}: at {middle} px");
            let style = theme(dark, density).controls.slider;
            let down = style.thumb_shadow.expect("the look's shadow").dy;
            let middle = s[1] + s[3] / 2.0;
            let want = (y + down) * SCALE;
            assert!((middle - want).abs() < 0.01, "{what}: at {middle} px down");
            assert_nothing_is_cut(&app, &format!("{what}, at rest"));
            let quads = testing::instances(app.scene()).quads.len();
            app.hover(x, y);
            app.settle();
            let hovered = testing::instances(app.scene()).quads.len();
            assert_eq!(hovered, quads + 1, "{what}: the halo");
            assert_nothing_is_cut(&app, &format!("{what}, hovered"));
            let now = app.now_ns();
            let down = PointerEvent::touch(PointerPhase::Down, 0, x * SCALE, y * SCALE, now);
            app.app_mut().pointer(down);
            app.settle();
            assert_nothing_is_cut(&app, &format!("{what}, pressed"));
        }
    }
}

#[test]
fn glass_slider_is_reached_over_the_target() {
    for density in [Density::Touch, Density::Compact] {
        let (mut app, changes) = app(false, density);
        let t = theme(false, density);
        let b = app.node(&Finder::label(NAME)).bounds_dp;
        let drawn = (b.y1 - b.y0) as f32;
        assert_eq!(
            drawn, t.controls.slider.height,
            "{density:?}: drawn at its height"
        );
        let reach = (t.controls.min_target - drawn) / 2.0;
        let x = ((b.x0 + b.x1) / 2.0) as f32 + 40.0;
        app.tap_at(x, b.y0 as f32 - reach + 0.5);
        assert_eq!(
            changes.borrow().len(),
            1,
            "{density:?}: above the drawn box"
        );
        app.tap_at(x - 80.0, b.y1 as f32 + reach - 0.5);
        assert_eq!(changes.borrow().len(), 2, "{density:?}: below it");
        app.tap_at(x, b.y0 as f32 - reach - 1.0);
        assert_eq!(changes.borrow().len(), 2, "{density:?}: past the target");
    }
}
