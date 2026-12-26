//! The checkbox's check and the radio's dot in the Glass look under an app's or the platform's
//! accent: each is a mark on the accent fill, so it reaches the 3:1 of a mark against it whatever
//! the accent (the phone's dynamic accent drew a white check on a light peach). The switch's knob
//! stays white, as Apple's is on every tint.

use framebind_core::{Density, Rgba, signal, testing};
use framebind_look_glass::GLASS;
use framebind_render::instances::QuadInstance;
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{
    Accent, LookInput, checkbox, column, contrast_ratio_linear, radio, radio_group, set_look,
};

const SCALE: f32 = 2.0;

/// The phone's dynamic accent (#8F4C36 for light, #FFB59E for dark), and two mid-greys on each
/// side of where white stops reaching 4.5:1 (#767676 4.54:1, #777777 4.48:1).
const HARD_ACCENTS: [Rgba; 4] = [
    Rgba(0x8F, 0x4C, 0x36, 255),
    Rgba(0xFF, 0xB5, 0x9E, 255),
    Rgba(0x76, 0x76, 0x76, 255),
    Rgba(0x77, 0x77, 0x77, 255),
];

/// The least contrast of a mark on what it is drawn on (WCAG 1.4.11, non-text contrast).
const MIN_MARK_CONTRAST: f32 = 3.0;

/// A checked checkbox and a chosen radio, both enabled (one with no change handler draws faded),
/// in the Glass look with `color` as its accent in both
/// themes, at `density`, in the dark theme when `dark`.
fn app(color: Rgba, dark: bool, density: Density) -> TestApp {
    let mut app = TestApp::from_config(
        TestAppConfig {
            width_px: 800,
            height_px: 1600,
            scale: SCALE,
            ..TestAppConfig::default()
        },
        || {
            let choice = signal(Some(0_usize));
            column((
                checkbox("Remember me").toggled(|| true).on_change(|_| {}),
                radio_group([radio("Email")])
                    .selected(move || choice.get())
                    .on_change(move |i| choice.set(Some(i))),
            ))
            .padding(20.0)
        },
    );
    app.update(|| set_look(GLASS.with_accent(Accent::new(color, color))));
    app.app_mut().set_density(density);
    app.app_mut().set_system_dark(dark);
    app.settle();
    app
}

/// The quads of `side` dp square, top to bottom: at `Touch` the box and the ring are both
/// 22 dp, and the checkbox is above the radio.
fn squares(app: &TestApp, side: f32) -> Vec<QuadInstance> {
    let mut found: Vec<_> = testing::instances(app.scene())
        .quads
        .into_iter()
        .filter(|q| q.bounds[2..] == [side * SCALE, side * SCALE])
        .collect();
    found.sort_by(|a, b| a.bounds[1].total_cmp(&b.bounds[1]));
    found
}

#[test]
fn check_and_dot_read_on_any_accent() {
    let mut failures = Vec::new();
    for color in HARD_ACCENTS {
        for dark in [false, true] {
            for density in [Density::Touch, Density::Compact] {
                let app = app(color, dark, density);
                let controls = GLASS
                    .with_accent(Accent::new(color, color))
                    .theme(LookInput::new(dark, density, false, false, false))
                    .controls;
                let filled = squares(&app, controls.checkbox.box_size)[0];
                let ring = *squares(&app, controls.radio.size).last().expect("the ring");
                let dot = squares(&app, controls.radio.dot_size);
                assert_eq!(dot.len(), 1, "one dot");
                let dot = dot[0];
                let glyphs = testing::instances(app.scene()).glyphs;
                // The check is the one glyph inside the box.
                let check = glyphs
                    .iter()
                    .find(|g| {
                        g.bounds[0] >= filled.bounds[0]
                            && g.bounds[1] >= filled.bounds[1]
                            && g.bounds[0] + g.bounds[2] <= filled.bounds[0] + filled.bounds[2]
                            && g.bounds[1] + g.bounds[3] <= filled.bounds[1] + filled.bounds[3]
                    })
                    .expect("the check")
                    .color;
                for (name, mark, fill) in
                    [("check", check, filled.fill), ("dot", dot.fill, ring.fill)]
                {
                    let ratio = contrast_ratio_linear(mark, fill);
                    if ratio < MIN_MARK_CONTRAST {
                        failures.push(format!(
                            "{color:?} dark {dark} {density:?} {name}: {ratio:.2}"
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn the_switch_knob_stays_white_on_an_accent() {
    for color in HARD_ACCENTS {
        for dark in [false, true] {
            for density in [Density::Touch, Density::Compact] {
                let colors = GLASS
                    .with_accent(Accent::new(color, color))
                    .theme(LookInput::new(dark, density, false, false, false))
                    .colors;
                assert_eq!(
                    colors.switch_knob,
                    Rgba(255, 255, 255, 255),
                    "{color:?} dark {dark} {density:?}"
                );
            }
        }
    }
}
