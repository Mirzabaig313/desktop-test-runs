//! The pack's tests, driven through an `App` with a real font, as the component contract asks.
//! They use only the public API of the framework crates and the contract's three
//! dev-dependencies (`framebind-text`, `framebind-render`, `accesskit`); `harness.rs` uses
//! `framebind-test` instead.

use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use framebind_core::plugin::{Outgoing, PluginError, TestNative, Writer};
use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BuildCx, ElementId, MAX_POLYLINE_POINTS, Rgba, Signal, TextPainter, View, signal,
};
use framebind_plugin_demo::CHANNEL;
use framebind_render::color::to_linear_premul;
use framebind_text::Font;
use framebind_widgets::{
    ColorRole, DEFAULT_LOOK, LookInput, Theme, column, default_theme, set_look,
};

use super::*;

mod harness;

const FONT: &[u8] = include_bytes!("../../tests/fixtures/MPLUS1p-Latin.ttf");

/// One frame's length, in ns.
const FRAME_NS: i64 = 16_666_667;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// What a test reads back from the app it built.
struct Built<T> {
    app: App,
    /// The view's root element.
    root: Rc<Cell<Option<ElementId>>>,
    /// The signal the view reads.
    input: T,
    /// How many times the root closure built.
    builds: Rc<Cell<u32>>,
}

impl<T> Built<T> {
    fn root(&self) -> ElementId {
        self.root.get().expect("built")
    }
}

/// Builds its view and records the view's root element: a column holds it in the tests, so
/// the view is sized by its content, as on a page, not stretched over the whole viewport.
struct Probe<V>(V, Rc<Cell<Option<ElementId>>>);

impl<V: View> View for Probe<V> {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let e = self.0.build(cx);
        self.1.set(Some(e));
        e
    }
}

/// An app whose root is `make(input)` in a column, the input a signal made in the app's
/// runtime, at a viewport scale of 2 so layout numbers are dp.
fn build<T: Copy + 'static, V: View + 'static>(
    initial: T,
    make: impl Fn(Signal<T>) -> V + 'static,
) -> Built<Signal<T>> {
    let root: Rc<Cell<Option<ElementId>>> = Rc::default();
    let builds = Rc::new(Cell::new(0));
    let input: Rc<Cell<Option<Signal<T>>>> = Rc::default();
    let (slot, b, i) = (root.clone(), builds.clone(), input.clone());
    let mut app = App::new(painter(), move || {
        let s = signal(initial);
        i.set(Some(s));
        move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            column((Probe(make(s), slot.clone()),)).build(cx)
        }
    });
    app.set_viewport(400, 800, 2.0);
    let input = input.get().expect("made");
    Built {
        app,
        root,
        input,
        builds,
    }
}

/// The sparkline's input: a list of values, set by the test.
fn build_sparkline(initial: Vec<f32>) -> Built<Signal<Vec<f32>>> {
    let root: Rc<Cell<Option<ElementId>>> = Rc::default();
    let builds = Rc::new(Cell::new(0));
    let input: Rc<Cell<Option<Signal<Vec<f32>>>>> = Rc::default();
    let (slot, b, i) = (root.clone(), builds.clone(), input.clone());
    let mut app = App::new(painter(), move || {
        let s = signal(initial);
        i.set(Some(s));
        move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            column((Probe(sparkline(move || s.get()), slot.clone()),)).build(cx)
        }
    });
    app.set_viewport(400, 800, 2.0);
    let input = input.get().expect("made");
    Built {
        app,
        root,
        input,
        builds,
    }
}

/// `[shadows, glass, quads, pictures, lines, glyphs, color glyphs]` of a fresh frame.
fn counts(app: &mut App) -> [usize; 7] {
    app.repaint_all();
    app.frame(0).expect("frame").scene.instance_counts()
}

/// The nodes of the accessibility tree with `role` and `label`, as `(value, live)`.
fn nodes(app: &mut App, role: accesskit::Role, label: &str) -> Vec<(Option<String>, bool)> {
    app.accessibility_tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == role && n.label() == Some(label))
        .map(|(_, n)| {
            (
                n.value().map(str::to_owned),
                n.live() == Some(accesskit::Live::Polite),
            )
        })
        .collect()
}

/// Every label and value in the accessibility tree.
fn texts(app: &mut App) -> Vec<String> {
    app.accessibility_tree()
        .nodes
        .iter()
        .flat_map(|(_, n)| [n.label(), n.value()])
        .flatten()
        .map(str::to_owned)
        .collect()
}

/// Draws steady frames and asserts that none touched what could allocate: no reactive node
/// made, nothing measured or laid out again, the same scene in the same room (rule 6, the
/// step-pinning way), and that the app asks for no frame at rest.
fn assert_steady(app: &mut App) {
    let mut now = 0;
    let mut frame = |app: &mut App| {
        now += FRAME_NS;
        app.repaint_all();
        let drawn = app.frame(now).expect("invalidated");
        assert!(!drawn.wants_next, "asks for no next frame");
        let seen = (
            drawn.scene.instance_counts(),
            drawn.scene.instance_capacities(),
        );
        app.recycle_scene(drawn.scene);
        seen
    };
    // Warm up: the first frames lay the text out, subscribe the reads, grow the scene.
    frame(app);
    let seen = frame(app);
    let nodes = AppCounts::of(app).live_reactive_nodes;
    let (measures, layouts) = (
        AppCounts::of(app).measure_calls,
        AppCounts::of(app).layout_passes,
    );
    for _ in 0..10 {
        assert_eq!(frame(app), seen, "the same scene, in the same room");
    }
    assert_eq!(
        AppCounts::of(app).live_reactive_nodes,
        nodes,
        "no reactive node made"
    );
    assert_eq!(
        AppCounts::of(app).measure_calls,
        measures,
        "nothing measured again"
    );
    assert_eq!(
        AppCounts::of(app).layout_passes,
        layouts,
        "nothing laid out again"
    );
    assert!(app.frame(now + FRAME_NS).is_none(), "no frame at rest");
}

// The strength meter.

#[test]
fn strength_meter_fills_one_segment_per_point() {
    let mut b = build(2_u8, |s| strength_meter(move || s.get()));
    let light = default_theme(false).colors;
    let frame = b.app.frame(0).expect("frame");
    let scene = testing::instances(&frame.scene);
    let fills: Vec<_> = scene.quads.iter().map(|q| q.fill).collect();
    let (danger, outline) = (
        to_linear_premul(light.danger),
        to_linear_premul(light.outline),
    );
    assert_eq!(
        fills,
        [danger, danger, outline, outline],
        "two of four, weak"
    );
    assert_eq!(scene.glyphs.len(), "Fair".len(), "the word under the bar");
    assert!(
        scene.glyphs.iter().all(|g| g.color == danger),
        "in the bar's colour"
    );

    b.app.update(|| b.input.set(4));
    let frame = b.app.frame(0).expect("repaint");
    let scene = testing::instances(&frame.scene);
    let primary = to_linear_premul(light.primary);
    assert!(
        scene.quads.iter().all(|q| q.fill == primary),
        "all four, strong"
    );
    assert_eq!(scene.glyphs.len(), "Strong".len());

    b.app.update(|| b.input.set(0));
    let [_, _, quads, _, _, glyphs, _] = counts(&mut b.app);
    assert_eq!(quads, 4, "four empty segments");
    assert_eq!(glyphs, "Tooweak".len(), "the space draws no glyph");
    let scene = b.app.frame(0);
    assert!(scene.is_none(), "nothing changed since the last frame");
}

#[test]
fn strength_meter_clamps_a_score_over_four() {
    let mut b = build(200_u8, |s| strength_meter(move || s.get()));
    let primary = to_linear_premul(default_theme(false).colors.primary);
    let frame = b.app.frame(0).expect("frame");
    let quads = testing::instances(&frame.scene).quads;
    assert_eq!(quads.len(), 4);
    assert!(quads.iter().all(|q| q.fill == primary));
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Password strength"),
        [(Some("Strong, 4 of 4".to_owned()), false)]
    );
}

#[test]
fn strength_meter_is_one_labelled_image_whose_value_is_the_level() {
    let mut b = build(1_u8, |s| strength_meter(move || s.get()));
    b.app.frame(0).expect("frame");
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Password strength"),
        [(Some("Weak, 1 of 4".to_owned()), false)]
    );
    let all = texts(&mut b.app);
    assert_eq!(
        all.iter().filter(|t| t.contains("Weak")).count(),
        1,
        "the word under the bar is not read twice: {all:?}"
    );

    b.app.update(|| b.input.set(3));
    b.app.frame(0).expect("repaint");
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Password strength"),
        [(Some("Good, 3 of 4".to_owned()), false)]
    );
}

#[test]
fn strength_meter_follows_text_and_theme_without_rebuild() {
    let mut b = build(3_u8, |s| strength_meter(move || s.get()));
    let frame = b.app.frame(0).expect("frame");
    let light = testing::instances(&frame.scene);
    let height = b.app.layout_of(b.root()).expect("alive").h;

    b.app.set_system_dark(true);
    let frame = b.app.frame(0).expect("dark repaint");
    let dark = testing::instances(&frame.scene);
    let primary = to_linear_premul(default_theme(true).colors.primary);
    assert_eq!(dark.quads[0].fill, primary, "a dark theme's colours");
    assert_ne!(dark.quads[0].fill, light.quads[0].fill);
    assert_eq!(
        dark.quads[3].fill,
        to_linear_premul(default_theme(true).colors.outline)
    );

    b.app.set_font_scale(2.0);
    b.app.frame(0).expect("font scale relayout");
    let taller = b.app.layout_of(b.root()).expect("alive").h;
    assert!(
        taller > height,
        "the word drives the height: {height} → {taller}"
    );

    let before = b.app.frame(0).map(|f| testing::instances(&f.scene).glyphs);
    assert!(before.is_none(), "at rest");
    b.app.repaint_all();
    let regular = testing::instances(&b.app.frame(0).expect("frame").scene).glyphs;
    b.app.set_font_weight_adjustment(300);
    let bold = testing::instances(&b.app.frame(0).expect("bold relayout").scene).glyphs;
    assert_ne!(
        regular.iter().map(|g| g.uv).collect::<Vec<_>>(),
        bold.iter().map(|g| g.uv).collect::<Vec<_>>(),
        "bold glyphs"
    );
    assert_eq!(b.builds.get(), 1, "never rebuilt");
}

#[test]
fn strength_meter_is_named_by_the_label_an_app_gives() {
    let mut b = build(1_u8, |s| {
        strength_meter(move || s.get()).label("Passphrase strength")
    });
    b.app.frame(0).expect("frame");
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Passphrase strength"),
        [(Some("Weak, 1 of 4".to_owned()), false)]
    );
    assert!(nodes(&mut b.app, accesskit::Role::Image, "Password strength").is_empty());
}

#[test]
fn strength_meter_shows_and_reads_app_words() {
    let words = ["Zu schwach", "Schwach", "Mittel", "Gut", "Stark"];
    let mut b = build(1_u8, move |s| strength_meter(move || s.get()).words(words));
    let frame = b.app.frame(0).expect("frame");
    assert_eq!(
        testing::instances(&frame.scene).glyphs.len(),
        "Schwach".len(),
        "the app's word under the bar"
    );
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Password strength"),
        [(Some("Schwach, 1 of 4".to_owned()), false)]
    );

    b.app.update(|| b.input.set(3));
    let frame = b.app.frame(0).expect("repaint");
    assert_eq!(testing::instances(&frame.scene).glyphs.len(), "Gut".len());
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Password strength"),
        [(Some("Gut, 3 of 4".to_owned()), false)]
    );
}

#[test]
fn strength_meter_reads_the_sentence_an_app_makes_of_word_and_score() {
    let mut b = build(1_u8, |s| {
        strength_meter(move || s.get())
            .describe(|word, score| format!("{word}: {score} von {MAX_STRENGTH}"))
    });
    b.app.frame(0).expect("frame");
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Password strength"),
        [(Some("Weak: 1 von 4".to_owned()), false)]
    );
    b.app.update(|| b.input.set(9));
    b.app.frame(0).expect("repaint");
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Password strength"),
        [(Some("Strong: 4 von 4".to_owned()), false)],
        "the score passed is held to the maximum"
    );
}

#[test]
fn strength_meter_describes_its_score_only_when_it_changes() {
    let calls = Rc::new(Cell::new(0_u32));
    let c = calls.clone();
    let mut b = build(1_u8, move |s| {
        let c = c.clone();
        strength_meter(move || s.get()).describe(move |word, _| {
            c.set(c.get() + 1);
            word.to_owned()
        })
    });
    b.app.frame(0).expect("frame");
    b.app.accessibility_tree();
    let first = calls.get();
    assert!(first >= 1, "described at the build");
    repaint_without_new_input(&mut b.app);
    assert_eq!(calls.get(), first, "no new score, no new sentence");
    b.app.update(|| b.input.set(3));
    b.app.frame(0).expect("repaint");
    b.app.accessibility_tree();
    assert_eq!(calls.get(), first + 1, "one new sentence for a new score");
}

#[test]
fn strength_meter_allocates_nothing_per_frame_at_rest() {
    let mut b = build(2_u8, |s| strength_meter(move || s.get()));
    assert_steady(&mut b.app);
}

// The sparkline.

/// The lines of a fresh frame as `(from, to)` in dp (the viewport scale is 2).
fn segments(app: &mut App) -> Vec<[f32; 4]> {
    app.repaint_all();
    let frame = app.frame(0).expect("frame");
    testing::instances(&frame.scene)
        .lines
        .iter()
        .map(|l| l.points.map(|p| p / 2.0))
        .collect()
}

#[test]
fn sparkline_draws_one_segment_per_pair_of_values() {
    let mut b = build_sparkline(vec![1.0, 3.0, 2.0, 5.0]);
    let primary = to_linear_premul(default_theme(false).colors.primary);
    let frame = b.app.frame(0).expect("frame");
    let lines = testing::instances(&frame.scene).lines;
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|l| l.color == primary), "the theme's role");

    let segs = segments(&mut b.app);
    let frame = b.app.layout_of(b.root()).expect("alive");
    // The lowest value sits at the bottom, the highest at the top, oldest on the left.
    let (first, last) = (segs[0], segs[2]);
    assert!(first[0] < last[2], "left to right");
    assert!(first[1] > last[3], "1.0 is below 5.0");
    assert!(
        first[0] >= frame.x && last[2] <= frame.x + frame.w,
        "inside its box"
    );
    assert!(last[3] >= frame.y && first[1] <= frame.y + frame.h);

    b.app.update(|| b.input.set(vec![1.0, 2.0]));
    assert_eq!(segments(&mut b.app).len(), 1, "a new series repaints");
    assert_eq!(b.builds.get(), 1, "never rebuilt");
}

#[test]
fn sparkline_with_no_values_draws_nothing_and_says_so() {
    let mut b = build_sparkline(Vec::new());
    assert_eq!(counts(&mut b.app), [0; 7]);
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Trend"),
        [(Some("No data".to_owned()), false)]
    );
}

#[test]
fn sparkline_with_one_value_draws_a_dot_in_the_middle() {
    let mut b = build_sparkline(vec![7.0]);
    let segs = segments(&mut b.app);
    let frame = b.app.layout_of(b.root()).expect("alive");
    assert_eq!(segs.len(), 1);
    let [x0, y0, x1, y1] = segs[0];
    assert_eq!((x0, y0), (x1, y1), "a zero-length line is a dot");
    assert!((x0 - (frame.x + frame.w / 2.0)).abs() < 0.01);
    assert!((y0 - (frame.y + frame.h / 2.0)).abs() < 0.01);
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Trend"),
        [(Some("1 value, last 7".to_owned()), false)]
    );
}

#[test]
fn sparkline_of_equal_values_is_a_flat_line_in_the_middle() {
    let mut b = build_sparkline(vec![2.0, 2.0, 2.0]);
    let segs = segments(&mut b.app);
    let frame = b.app.layout_of(b.root()).expect("alive");
    assert_eq!(segs.len(), 2);
    for [_, y0, _, y1] in segs {
        assert!((y0 - (frame.y + frame.h / 2.0)).abs() < 0.01);
        assert_eq!(y0, y1);
    }
}

#[test]
fn sparkline_leaves_out_values_that_are_not_finite() {
    let mut b = build_sparkline(vec![
        1.0,
        f32::NAN,
        2.0,
        f32::INFINITY,
        3.0,
        f32::NEG_INFINITY,
    ]);
    let segs = segments(&mut b.app);
    assert_eq!(segs.len(), 2, "1, 2 and 3 joined");
    assert!(segs.iter().flatten().all(|v| v.is_finite()));
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Trend"),
        [(Some("3 values, low 1, high 3, last 3".to_owned()), false)]
    );

    b.app.update(|| b.input.set(vec![f32::NAN, f32::NAN]));
    assert!(
        segments(&mut b.app).is_empty(),
        "nothing finite, nothing drawn"
    );
}

#[test]
fn sparkline_spans_the_whole_f32_range() {
    let mut b = build_sparkline(vec![f32::MIN, 0.0, f32::MAX]);
    let segs = segments(&mut b.app);
    let frame = b.app.layout_of(b.root()).expect("alive");
    assert_eq!(segs.len(), 2);
    assert!(segs.iter().flatten().all(|v| v.is_finite()), "{segs:?}");
    // The stroke keeps half its width (1 dp) from the edges.
    let (bottom, top) = (frame.y + frame.h - 1.0, frame.y + 1.0);
    assert!(
        (segs[0][1] - bottom).abs() < 0.01,
        "MIN at the bottom: {segs:?}"
    );
    assert!((segs[1][3] - top).abs() < 0.01, "MAX at the top: {segs:?}");
    assert!(
        (segs[0][3] - (frame.y + frame.h / 2.0)).abs() < 0.01,
        "0 in the middle"
    );
}

#[test]
fn sparkline_keeps_the_latest_values_up_to_the_polyline_cap() {
    let values: Vec<f32> = (0..5_000_u16).map(f32::from).collect();
    let mut b = build_sparkline(values);
    assert_eq!(segments(&mut b.app).len(), MAX_POLYLINE_POINTS - 1);
    let low = 5_000 - MAX_POLYLINE_POINTS;
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Trend"),
        [(
            Some(format!(
                "{MAX_POLYLINE_POINTS} values, low {low}, high 4999, last 4999"
            )),
            false
        )]
    );
}

#[test]
fn sparkline_takes_a_colour_role_and_a_label() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| {
            sparkline(|| vec![0.0, 1.0])
                .color(ColorRole::Danger)
                .label(|| "Failed sign-ins".to_owned())
                .build(cx)
        }
    });
    app.set_viewport(400, 800, 2.0);
    let frame = app.frame(0).expect("frame");
    let lines = testing::instances(&frame.scene).lines;
    assert_eq!(
        lines[0].color,
        to_linear_premul(default_theme(false).colors.danger)
    );
    assert_eq!(
        nodes(&mut app, accesskit::Role::Image, "Failed sign-ins"),
        [(Some("2 values, low 0, high 1, last 1".to_owned()), false)]
    );
    app.set_system_dark(true);
    let frame = app.frame(0).expect("dark repaint");
    let lines = testing::instances(&frame.scene).lines;
    assert_eq!(
        lines[0].color,
        to_linear_premul(default_theme(true).colors.danger)
    );
}

#[test]
fn sparkline_is_named_by_a_fixed_label_an_app_gives() {
    let mut app = App::new(painter(), || {
        |cx: &mut BuildCx| sparkline(|| vec![0.0, 1.0]).label("Weekly steps").build(cx)
    });
    app.set_viewport(400, 800, 2.0);
    app.frame(0).expect("frame");
    assert_eq!(
        nodes(&mut app, accesskit::Role::Image, "Weekly steps"),
        [(Some("2 values, low 0, high 1, last 1".to_owned()), false)]
    );
    assert!(nodes(&mut app, accesskit::Role::Image, "Trend").is_empty());
}

/// A sparkline of fixed values, with the app's words for its value.
fn build_described_sparkline(initial: Vec<f32>) -> Built<Signal<u8>> {
    build(0_u8, move |_| {
        let values = initial.clone();
        sparkline(move || values.clone())
            .no_data("Keine Daten")
            .describe(|count, low, high, last| {
                format!("{count} Werte, von {low} bis {high}, zuletzt {last}")
            })
    })
}

#[test]
fn sparkline_with_no_values_says_the_words_an_app_gives() {
    let mut b = build_described_sparkline(Vec::new());
    b.app.frame(0).expect("frame");
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Trend"),
        [(Some("Keine Daten".to_owned()), false)]
    );
}

#[test]
fn sparkline_reads_the_sentence_an_app_makes_of_its_numbers() {
    let mut b = build_described_sparkline(vec![3.0, f32::NAN, 1.0, 5.0, 2.0]);
    b.app.frame(0).expect("frame");
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Image, "Trend"),
        [(Some("4 Werte, von 1 bis 5, zuletzt 2".to_owned()), false)],
        "the drawn values only: the NaN is left out"
    );
}

/// Draws a repaint for a reason that is not the widget's input: dark mode, then frames with
/// everything repainted.
fn repaint_without_new_input(app: &mut App) {
    app.set_system_dark(true);
    app.frame(0).expect("dark repaint");
    for _ in 0..3 {
        app.repaint_all();
        app.frame(0).expect("repaint");
    }
    app.accessibility_tree();
}

#[test]
fn sparkline_describes_its_values_only_when_they_change() {
    let calls = Rc::new(Cell::new(0_u32));
    let c = calls.clone();
    let mut b = build(1_u8, move |s| {
        let c = c.clone();
        sparkline(move || vec![0.0, f32::from(s.get())]).describe(move |count, _, _, _| {
            c.set(c.get() + 1);
            format!("{count}")
        })
    });
    b.app.frame(0).expect("frame");
    b.app.accessibility_tree();
    let first = calls.get();
    assert!(first >= 1, "described at the build");
    repaint_without_new_input(&mut b.app);
    assert_eq!(calls.get(), first, "no new values, no new sentence");
    b.app.update(|| b.input.set(2));
    b.app.frame(0).expect("repaint");
    b.app.accessibility_tree();
    assert_eq!(calls.get(), first + 1, "one new sentence for new values");
}

#[test]
fn sparkline_allocates_nothing_per_frame_at_rest() {
    let values: Vec<f32> = (0..64_u8).map(|i| f32::from(i % 7)).collect();
    let mut b = build_sparkline(values);
    assert_steady(&mut b.app);
}

#[test]
fn sparkline_does_not_ask_for_its_values_on_steady_frames() {
    let calls = Rc::new(Cell::new(0_u32));
    let c = calls.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let c = c.clone();
            column((sparkline(move || {
                c.set(c.get() + 1);
                vec![1.0, 4.0, 2.0]
            }),))
            .build(cx)
        }
    });
    app.set_viewport(400, 800, 2.0);
    app.frame(0).expect("frame");
    let before = calls.get();
    assert!(before >= 1, "read for the first paint");
    assert_steady(&mut app);
    assert_eq!(
        calls.get(),
        before,
        "values() runs only when what it reads changes"
    );
}

// The device badge.

/// The demo plugin's device-info reply.
fn device_reply(model: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.str(model).str("16").str("1.0");
    w.finish()
}

/// The badge's state: the value of the one live label named "Device" (the visible line is
/// "Device: " and the state).
fn badge_line(app: &mut App) -> String {
    app.frame(0);
    let found = nodes(app, accesskit::Role::Label, "Device");
    let [(Some(value), true)] = found.as_slice() else {
        panic!("one live label named Device: {found:?}");
    };
    value.clone()
}

/// An app showing only the badge, and how many times its root built.
fn badge_app() -> (App, Rc<Cell<u32>>) {
    let builds = Rc::new(Cell::new(0));
    let b = builds.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            device_badge().build(cx)
        }
    });
    app.set_viewport(400, 800, 2.0);
    (app, builds)
}

/// Installs a fake native side and checks the badge's build sent it exactly one device-info
/// call (held until now: the app builds its view before a host sets a native side). Returns
/// the native side and the call's id.
fn take_the_call(app: &mut App) -> (Arc<TestNative>, u64) {
    let native = TestNative::install(app);
    let sent = native.take();
    let [
        Outgoing::Call {
            id,
            channel,
            method,
            payload,
            ..
        },
    ] = sent.as_slice()
    else {
        panic!("one call: {sent:?}");
    };
    assert_eq!((*channel, *method), (CHANNEL.name(), 1), "device info");
    assert!(payload.is_empty());
    (native, *id)
}

/// Answers the badge's call with `result`; the next frame delivers it.
fn answer_the_call(app: &mut App, result: Result<Vec<u8>, PluginError>) -> Arc<TestNative> {
    let (native, id) = take_the_call(app);
    assert!(app.plugin_bridge().reply(id, result));
    native
}

#[test]
fn device_badge_shows_the_model_the_plugin_answers() {
    let (mut app, _) = badge_app();
    let (_native, id) = take_the_call(&mut app);
    assert_eq!(badge_line(&mut app), "Asking…", "no answer yet");
    assert!(app.plugin_bridge().reply(id, Ok(device_reply("Pixel 9"))));
    assert_eq!(badge_line(&mut app), "Pixel 9", "the frame delivers it");
    assert!(
        texts(&mut app).iter().all(|t| t != "16" && t != "1.0"),
        "the model only"
    );
}

#[test]
fn device_badge_shows_missing_without_a_native_side() {
    let (mut app, _) = badge_app();
    // The call is held for a native side; the first frame's delivery, with still none set,
    // answers it Missing.
    assert_eq!(badge_line(&mut app), "Plugin missing");
}

#[test]
fn device_badge_shows_other_failures_as_unknown() {
    let (mut app, _) = badge_app();
    let _native = answer_the_call(&mut app, Err(PluginError::TimedOut));
    assert_eq!(badge_line(&mut app), "Unknown");

    // A reply that does not decode is a bad message: unknown too.
    let (mut app, _) = badge_app();
    let _native = answer_the_call(&mut app, Ok(vec![1, 2, 3]));
    assert_eq!(badge_line(&mut app), "Unknown");
}

#[test]
fn device_badge_follows_theme_and_rests_without_rebuild() {
    let (mut app, builds) = badge_app();
    let native = answer_the_call(&mut app, Ok(device_reply("Pixel 9")));
    let glyphs = testing::instances(&app.frame(0).expect("frame").scene).glyphs;
    let ink = to_linear_premul(default_theme(false).colors.on_surface);
    assert!(!glyphs.is_empty() && glyphs.iter().all(|g| g.color == ink));
    app.set_system_dark(true);
    let glyphs = testing::instances(&app.frame(0).expect("dark").scene).glyphs;
    let ink = to_linear_premul(default_theme(true).colors.on_surface);
    assert!(glyphs.iter().all(|g| g.color == ink));

    // Font scale and bold text reach the line through its bindings.
    app.set_font_scale(2.0);
    let scaled = testing::instances(&app.frame(0).expect("font scale").scene).glyphs;
    let height = |g: &[framebind_render::instances::GlyphInstance]| g[0].bounds[3];
    assert!(height(&scaled) > height(&glyphs), "bigger glyphs");
    app.set_font_weight_adjustment(300);
    let bold = testing::instances(&app.frame(0).expect("bold").scene).glyphs;
    assert_ne!(
        scaled.iter().map(|g| g.uv).collect::<Vec<_>>(),
        bold.iter().map(|g| g.uv).collect::<Vec<_>>(),
        "bold glyphs"
    );
    assert_eq!(builds.get(), 1, "never rebuilt");
    assert_steady(&mut app);
    assert!(native.take().is_empty(), "asked once, when built");
}

#[test]
fn device_badge_cancels_its_call_when_dropped_early() {
    let shown: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let slot = shown.clone();
    let mut app = App::new(painter(), move || {
        let show = signal(true);
        slot.set(Some(show));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_children(root, move |cx| {
                if show.get() {
                    vec![device_badge().build(cx)]
                } else {
                    Vec::new()
                }
            });
            root
        }
    });
    app.set_viewport(400, 800, 2.0);
    let show = shown.get().expect("made");
    let (native, id) = take_the_call(&mut app);
    app.update(|| show.set(false));
    assert_eq!(
        native.take(),
        [Outgoing::Cancel {
            id,
            channel: CHANNEL.name()
        }],
        "the badge's call goes with it"
    );
}

/// An app whose root shows the badge while the returned signal holds true.
fn toggled_badge_app() -> (App, Signal<bool>) {
    let shown: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let slot = shown.clone();
    let mut app = App::new(painter(), move || {
        let show = signal(true);
        slot.set(Some(show));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_children(root, move |cx| {
                if show.get() {
                    vec![device_badge().build(cx)]
                } else {
                    Vec::new()
                }
            });
            root
        }
    });
    app.set_viewport(400, 800, 2.0);
    (app, shown.get().expect("made"))
}

#[test]
fn a_second_badge_after_the_answer_makes_no_plugin_call() {
    let (mut app, show) = toggled_badge_app();
    let native = answer_the_call(&mut app, Ok(device_reply("Pixel 9")));
    assert_eq!(badge_line(&mut app), "Pixel 9");
    app.update(|| show.set(false));
    app.update(|| show.set(true));
    assert!(native.take().is_empty(), "the app knows the model");
    assert_eq!(badge_line(&mut app), "Pixel 9", "shown at once");
}

#[test]
fn a_badge_in_another_app_makes_its_own_call() {
    let (mut first, _) = badge_app();
    let _native = answer_the_call(&mut first, Ok(device_reply("Pixel 9")));
    assert_eq!(badge_line(&mut first), "Pixel 9");
    let (mut second, _) = badge_app();
    let (_second_native, _) = take_the_call(&mut second);
    assert_eq!(
        badge_line(&mut second),
        "Asking…",
        "the first app's answer is not this app's"
    );
}

/// A widget written outside `framebind-widgets` that takes a label as `impl Into<TextValue>`
/// and reads it through the public reader for its accessibility label.
struct Labelled(framebind_widgets::TextValue);

impl View for Labelled {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let label = self.0.into_reader();
        let e = framebind_widgets::text("•").build(cx);
        cx.bind_semantics(e, move || framebind_core::Semantics {
            role: framebind_core::Role::Label,
            label: Some(label()),
            ..framebind_core::Semantics::default()
        });
        e
    }
}

fn labelled(label: impl Into<framebind_widgets::TextValue>) -> Labelled {
    Labelled(label.into())
}

#[test]
fn text_value_is_readable_outside_its_crate() {
    let fixed: framebind_widgets::TextValue = "Save".into();
    assert_eq!(fixed.get(), "Save");
    let owned: framebind_widgets::TextValue = String::from("Saved").into();
    assert_eq!(owned.get(), "Saved");
    let followed: framebind_widgets::TextValue = (|| "Count".to_owned()).into();
    assert_eq!(followed.get(), "Count");
}

#[test]
fn a_label_read_through_the_public_reader_follows_its_signal() {
    let mut b = build(0u32, |s| labelled(move || format!("Count {}", s.get())));
    b.app.frame(0).expect("frame");
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Label, "Count 0").len(),
        1
    );
    // A label change alone repaints nothing, so no frame is drawn; the tree reads it.
    b.app.update(|| b.input.set(1));
    assert_eq!(
        nodes(&mut b.app, accesskit::Role::Label, "Count 1").len(),
        1
    );
    assert!(nodes(&mut b.app, accesskit::Role::Label, "Count 0").is_empty());
}

const LOOK_DANGER: Rgba = Rgba(250, 10, 10, 255);
const LOOK_OUTLINE: Rgba = Rgba(10, 250, 10, 255);
const LOOK_PRIMARY: Rgba = Rgba(10, 10, 250, 255);

fn recolour(_: LookInput, base: Theme) -> Theme {
    let mut themed = base;
    themed.colors = base
        .colors
        .with_role(ColorRole::Danger, LOOK_DANGER)
        .with_role(ColorRole::Outline, LOOK_OUTLINE)
        .with_role(ColorRole::Primary, LOOK_PRIMARY);
    themed
}

#[test]
fn the_pack_follows_the_installed_look_without_rebuild() {
    let builds = Rc::new(Cell::new(0));
    let counted = builds.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            counted.set(counted.get() + 1);
            column((strength_meter(|| 1), sparkline(|| vec![0.0, 1.0]))).build(cx)
        }
    });
    app.set_viewport(400, 800, 2.0);
    let frame = app.frame(0).expect("frame");
    let before = testing::instances(&frame.scene);
    let default = default_theme(false).colors;
    assert_eq!(before.quads[0].fill, to_linear_premul(default.danger));
    assert_eq!(before.lines[0].color, to_linear_premul(default.primary));

    app.update(|| set_look(DEFAULT_LOOK.with_adjust(recolour)));
    let frame = app.frame(0).expect("the look repaints");
    let after = testing::instances(&frame.scene);
    assert_eq!(after.quads[0].fill, to_linear_premul(LOOK_DANGER), "meter");
    assert_eq!(after.quads[3].fill, to_linear_premul(LOOK_OUTLINE), "meter");
    assert_eq!(after.lines[0].color, to_linear_premul(LOOK_PRIMARY), "line");
    assert_eq!(builds.get(), 1, "never rebuilt");
}
