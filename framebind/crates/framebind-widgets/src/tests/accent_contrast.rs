//! The label on an accent fill reads against whatever accent the platform gives (the phone's
//! dynamic accent made white labels on a light peach in the dark theme, 2026-12-20).

use framebind_core::{Density, Rgba, SystemAccent, signal, testing};
use framebind_render::instances::QuadInstance;
use framebind_test::{TestApp, TestAppConfig};

use super::{contrast, premul};
use crate::{
    DEFAULT_LOOK, LookInput, checkbox, column, contrast_ratio_linear, default_theme, radio,
    radio_group, set_look, switch,
};

/// The phone's dynamic accent (#8F4C36 for light, #FFB59E for dark), and two mid-greys on each
/// side of where white stops reaching 4.5:1: white on #767676 is 4.54:1, on #777777 4.48:1.
const HARD_ACCENTS: [Rgba; 4] = [
    Rgba(0x8F, 0x4C, 0x36, 255),
    Rgba(0xFF, 0xB5, 0x9E, 255),
    Rgba(0x76, 0x76, 0x76, 255),
    Rgba(0x77, 0x77, 0x77, 255),
];

/// The least contrast of a mark on what it is drawn on (WCAG 1.4.11, non-text contrast).
const MIN_MARK_CONTRAST: f32 = 3.0;

const SCALE: f32 = 2.0;

const WHITE: Rgba = Rgba(255, 255, 255, 255);
const BLACK: Rgba = Rgba(0, 0, 0, 255);

fn input(dark: bool, density: Density) -> LookInput {
    LookInput::new(dark, density, false, false, false)
}

/// Each accent in both themes (it is given as the light and the dark colour at once), at both
/// densities: the label on the filled button, at rest and pressed, holds 4.5:1.
#[test]
fn accent_labels_meet_the_contrast_bar() {
    let mut failures = Vec::new();
    for color in HARD_ACCENTS {
        let look = DEFAULT_LOOK.with_accent(SystemAccent::new(color, color).into());
        for dark in [false, true] {
            for density in [Density::Touch, Density::Compact] {
                let c = look.theme(input(dark, density)).colors;
                let pairs = [
                    ("on_primary/primary_fill", c.on_primary, c.primary_fill, 4.5),
                    (
                        "on_primary/primary_pressed",
                        c.on_primary,
                        c.primary_pressed,
                        4.5,
                    ),
                ];
                for (name, fg, bg, min) in pairs {
                    let ratio = contrast(fg, bg);
                    if ratio < min {
                        failures.push(format!(
                            "{color:?} dark {dark} {density:?} {name}: {ratio:.2} < {min}"
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The label is white while white reaches 4.5:1 and black from there on, so the flip sits
/// between the two greys.
#[test]
fn label_flips_to_black_where_white_stops_reading() {
    for (color, label) in [
        (HARD_ACCENTS[0], WHITE),
        (HARD_ACCENTS[1], BLACK),
        (HARD_ACCENTS[2], WHITE),
        (HARD_ACCENTS[3], BLACK),
    ] {
        let look = DEFAULT_LOOK.with_accent(SystemAccent::new(color, color).into());
        for dark in [false, true] {
            let c = look.theme(input(dark, Density::Touch)).colors;
            assert_eq!(c.on_primary, label, "{color:?} dark {dark}");
        }
    }
}

/// With no accent the look keeps its own label, knob and pressed fill.
#[test]
fn no_accent_keeps_the_looks_own_roles() {
    for dark in [false, true] {
        let own = DEFAULT_LOOK.theme(input(dark, Density::Touch)).colors;
        let base = default_theme(dark).colors;
        assert_eq!(own.on_primary, WHITE, "dark {dark}");
        assert_eq!(own.switch_knob, WHITE, "dark {dark}");
        assert_eq!(own.primary_pressed, base.primary_pressed, "dark {dark}");
    }
}

/// A switch that is on above one that is off, a checked checkbox and a chosen radio, all enabled
/// (one with no change handler draws faded), with `color` as the accent in both themes.
fn marks_app(color: Rgba, dark: bool, density: Density) -> TestApp {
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
                switch("On").toggled(|| true).on_change(|_| {}),
                switch("Off").toggled(|| false).on_change(|_| {}),
                checkbox("Checked").toggled(|| true).on_change(|_| {}),
                radio_group([radio("Chosen")])
                    .selected(move || choice.get())
                    .on_change(move |i| choice.set(Some(i))),
            ))
            .padding(20.0)
        },
    );
    let look = DEFAULT_LOOK.with_accent(SystemAccent::new(color, color).into());
    app.update(|| set_look(look));
    app.app_mut().set_density(density);
    app.app_mut().set_system_dark(dark);
    app.settle();
    app
}

/// The quads `width` by `height` dp, top to bottom.
fn quads_sized(app: &TestApp, width: f32, height: f32) -> Vec<QuadInstance> {
    let mut found: Vec<_> = testing::instances(app.scene())
        .quads
        .into_iter()
        .filter(|q| q.bounds[2..] == [width * SCALE, height * SCALE])
        .collect();
    found.sort_by(|a, b| a.bounds[1].total_cmp(&b.bounds[1]));
    found
}

/// The colour of the one glyph inside `outer`: the check in its box.
fn glyph_inside(app: &TestApp, outer: &QuadInstance) -> [f32; 4] {
    let b = outer.bounds;
    testing::instances(app.scene())
        .glyphs
        .iter()
        .find(|g| {
            let g = g.bounds;
            g[0] >= b[0] && g[1] >= b[1] && g[0] + g[2] <= b[0] + b[2] && g[1] + g[3] <= b[1] + b[3]
        })
        .expect("the check")
        .color
}

/// The marks drawn on the accent reach 3:1 against it: the knob on the on track, the check in
/// the filled box and the dot in the chosen ring. The knob on the off track, which is not the
/// accent, stays the look's own knob.
#[test]
fn accent_marks_read_and_the_off_knob_stays() {
    let mut failures = Vec::new();
    for color in HARD_ACCENTS {
        for dark in [false, true] {
            for density in [Density::Touch, Density::Compact] {
                let app = marks_app(color, dark, density);
                let controls = DEFAULT_LOOK.theme(input(dark, density)).controls;
                let own_knob = DEFAULT_LOOK.theme(input(dark, density)).colors.switch_knob;
                let sw = controls.switch;
                let tracks = quads_sized(&app, sw.track_width, sw.track_height);
                let knob_height = sw.track_height - 2.0 * sw.knob_inset;
                let knobs = quads_sized(&app, sw.knob_width, knob_height);
                assert_eq!((tracks.len(), knobs.len()), (2, 2), "two switches");
                let boxed = controls.checkbox.box_size;
                let filled = quads_sized(&app, boxed, boxed)[0];
                let ring_size = controls.radio.size;
                let ring = *quads_sized(&app, ring_size, ring_size)
                    .last()
                    .expect("ring");
                let dot_size = controls.radio.dot_size;
                let dot = quads_sized(&app, dot_size, dot_size)[0];
                let marks = [
                    ("knob on the on track", knobs[0].fill, tracks[0].fill),
                    ("check", glyph_inside(&app, &filled), filled.fill),
                    ("dot", dot.fill, ring.fill),
                ];
                for (name, mark, fill) in marks {
                    let ratio = contrast_ratio_linear(mark, fill);
                    if ratio < MIN_MARK_CONTRAST {
                        failures.push(format!(
                            "{color:?} dark {dark} {density:?} {name}: {ratio:.2}"
                        ));
                    }
                }
                if knobs[1].fill != premul(own_knob) {
                    failures.push(format!(
                        "{color:?} dark {dark} {density:?} off knob changed"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
