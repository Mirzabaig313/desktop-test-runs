//! The widgets driven through an `App`, checked at the `Scene` level (no GPU).

use framebind_core::testing;
use framebind_core::testing::AppCounts;
use std::cell::Cell;
use std::rc::Rc;

use accesskit::{NodeId, Rect, TreeUpdate};
use framebind_core::{
    App, BuildCx, Density, ElementId, Key, KeyEvent, LayoutFrame, Modifiers, PointerEvent,
    PointerPhase, Rgba, TextPainter, View,
};
use framebind_render::color::to_linear_premul;
use framebind_render::instances::QuadInstance;
use framebind_test::{TestApp, TestAppConfig};
use framebind_text::Font;

use crate::{
    ButtonVariant, ColorRole, DEFAULT_LOOK, LookInput, Theme, TypeRole, button, card, column,
    default_theme, divider, row, spacer, text,
};

/// Counts the heap operations a test thread makes inside `framebind_test::heap::count`.
#[global_allocator]
static HEAP: framebind_test::heap::CountingAllocator = framebind_test::heap::CountingAllocator;

const FONT: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Regular.ttf");

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// 2 s at 120 Hz, so a motion that never ends fails instead of hanging. An enter is 137 frames and
/// an exit 51.
pub(crate) const MAX_FRAMES: usize = 240;

pub(crate) fn close_to(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

/// The step, at 120 Hz, on which an underdamped spring from rest first reaches its target: `t = (pi
/// - acos(ratio)) / (omega * sqrt(1 - ratio^2))`, `omega = sqrt(stiffness)`.
pub(crate) fn first_reach_step(stiffness: f32, ratio: f32) -> u32 {
    let omega = f64::from(stiffness).sqrt();
    let ratio = f64::from(ratio);
    let t = (std::f64::consts::PI - ratio.acos()) / (omega * (1.0 - ratio * ratio).sqrt());
    (t * 120.0).ceil() as u32
}

/// Whether `fill` (linear premultiplied) is the sheet material's colour at some alpha above 0. In
/// Soft that is `Surface` in the light theme and `Fill` in the dark one.
pub(crate) fn is_sheet(fill: &[f32; 4], dark: bool) -> bool {
    let t = default_theme(dark);
    let base = premul(match t.materials.sheet {
        crate::Material::Solid(role) => t.colors.get(role),
        _ => t.colors.surface,
    });
    fill[3] > 0.0 && (0..3).all(|i| (fill[i] / fill[3] - base[i]).abs() < 0.002)
}

/// The alpha of the most opaque of `fills` in the theme's scrim colour, as a share of that colour's
/// alpha.
pub(crate) fn scrim_share(fills: impl Iterator<Item = [f32; 4]>, dark: bool) -> f32 {
    let scrim = premul(default_theme(dark).colors.scrim);
    fills
        .filter(|f| f[3] > 0.0 && f[3] <= scrim[3] + 0.002)
        .filter(|f| (0..3).all(|c| (f[c] / f[3] - scrim[c] / scrim[3]).abs() < 0.002))
        .map(|f| f[3] / scrim[3])
        .fold(0.0, f32::max)
}

pub(crate) fn button_node(app: &mut App, label: &str) -> NodeId {
    accessibility::labelled(&accessibility::tree(app), accesskit::Role::Button, label).0
}

/// Far more than any fixture here holds.
const WARM_NODES: usize = 4_096;

/// Grows the reactive arena and frees the nodes again, so no later frame pays for its growth.
pub(crate) fn warm_arena() {
    let scope = framebind_core::create_root_scope();
    scope.run(|| {
        (0..WARM_NODES).for_each(|_| {
            framebind_core::signal(0_u8);
        })
    });
    scope.dispose();
}

type Slot = Rc<Cell<Option<ElementId>>>;

/// Builds `view` and records its element id in `slot`.
fn probe<T: View + 'static>(view: T, slot: &Slot) -> impl View + 'static + use<T> {
    let slot = slot.clone();
    move |cx: &mut BuildCx| {
        let id = view.build(cx);
        slot.set(Some(id));
        id
    }
}

fn frame_of(app: &App, slot: &Slot) -> LayoutFrame {
    app.layout_of(slot.get().expect("built")).expect("alive")
}

fn quads(app: &TestApp) -> Vec<QuadInstance> {
    testing::instances(app.scene()).quads
}

/// A quad, or a glass surface as the fallback it stands in for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FilledBox {
    bounds: [f32; 4],
    radii: [f32; 4],
    fill: [f32; 4],
    border: [f32; 4],
    border_width: f32,
}

/// The filled boxes of the last frame. A surface of glass is a quad with core's `glass` feature off
/// and a glass surface with it on.
fn boxes(app: &TestApp) -> Vec<FilledBox> {
    let i = testing::instances(app.scene());
    let quads = i.quads.iter().map(|q| FilledBox {
        bounds: q.bounds,
        radii: q.radii,
        fill: q.fill,
        border: q.border,
        border_width: q.border_width,
    });
    let glass = i.glass.iter().map(|g| FilledBox {
        bounds: g.bounds,
        radii: g.radii,
        fill: g.fallback,
        border: g.border,
        border_width: g.border_width,
    });
    quads.chain(glass).collect()
}

fn quad_fills(app: &mut App) -> Vec<[f32; 4]> {
    let frame = app.frame(0).expect("a frame");
    testing::instances(&frame.scene)
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

const MS: i64 = 1_000_000;
const FRAME: i64 = 16_666_667;
const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};

fn label(s: &'static str) -> impl Fn() -> String + 'static {
    move || s.to_owned()
}

fn app_at<V: View + 'static>(w: u32, scale: f32, root: impl FnOnce() -> V + 'static) -> App {
    let mut app = App::new(painter(), root);
    app.set_viewport((w as f32 * scale) as u32, (800.0 * scale) as u32, scale);
    app.frame(0).expect("first frame");
    app
}

/// A phone of 400 × 800 dp.
fn phone_config(scale: f32) -> TestAppConfig {
    TestAppConfig {
        width_px: (400.0 * scale) as u32,
        height_px: (800.0 * scale) as u32,
        scale,
        ..TestAppConfig::default()
    }
}

fn key(app: &mut TestApp, key: Key) -> bool {
    app.app_mut()
        .key_event(KeyEvent::new(key, Modifiers::default()))
}

fn theme_at(dark: bool, density: Density) -> Theme {
    DEFAULT_LOOK.theme(LookInput::new(dark, density))
}

fn glyph_colors(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect()
}

/// Asserts that steady frames make no reactive node, measure and lay out nothing, and draw the same
/// scene in the same room, and that the app asks for no frame at rest.
fn assert_steady(app: &mut App) {
    let mut now = 0;
    let mut frame = |app: &mut App| {
        now += FRAME;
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
    // The first frames lay the text out, subscribe the reads and grow the scene.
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
    assert!(app.frame(now + FRAME).is_none(), "no frame at rest");
}

fn counted<V: View + 'static>(
    builds: &Rc<Cell<u32>>,
    view: impl Fn() -> V + 'static,
) -> impl FnOnce() -> Box<dyn Fn(&mut BuildCx) -> ElementId> + 'static {
    let b = Rc::clone(builds);
    move || {
        Box::new(move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            view().build(cx)
        })
    }
}

fn premul(c: Rgba) -> [f32; 4] {
    to_linear_premul(c)
}

/// Repaints first, so a frame is always drawn.
fn fills_at(app: &mut App, ns: i64) -> Vec<[f32; 4]> {
    app.repaint_all();
    let f = app.frame(ns).expect("drawn");
    testing::instances(&f.scene)
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

/// The colours of the glyph instances (text and icons) of a frame drawn at `ns`.
fn glyph_colors_at(app: &mut App, ns: i64) -> Vec<[f32; 4]> {
    app.repaint_all();
    let f = app.frame(ns).expect("drawn");
    testing::instances(&f.scene)
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect()
}

fn bounds(u: &TreeUpdate, id: NodeId) -> Rect {
    u.nodes
        .iter()
        .find(|(n, _)| *n == id)
        .and_then(|(_, n)| n.bounds())
        .expect("a node with bounds")
}

fn tap(app: &mut App, x: f32, y: f32) {
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, 0));
}

fn middle(r: Rect) -> (f32, f32) {
    (((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
}

/// Draws frames from `*ns` on, one every 16.7 ms, until one is not drawn or `max` were. Returns how
/// many were drawn, and whether the last one wanted another.
fn run_frames(app: &mut App, ns: &mut i64, max: usize) -> (usize, bool) {
    let mut drawn = 0;
    let mut wants = false;
    for _ in 0..max {
        *ns += FRAME;
        match app.frame(*ns) {
            Some(f) => {
                drawn += 1;
                wants = f.wants_next;
            }
            None => break,
        }
    }
    (drawn, wants)
}

/// The crate's [`contrast_ratio`](crate::contrast_ratio) as the `f64` the tests' thresholds are
/// written in.
fn contrast(a: Rgba, b: Rgba) -> f64 {
    f64::from(crate::contrast_ratio(a, b))
}

#[test]
fn text_pairs_meet_wcag_aa_in_both_themes() {
    for dark in [false, true] {
        let c = default_theme(dark).colors;
        let pairs = [
            ("on_surface/surface", c.on_surface, c.surface, 4.5),
            ("on_surface/background", c.on_surface, c.background, 4.5),
            (
                "on_surface_muted/surface",
                c.on_surface_muted,
                c.surface,
                4.5,
            ),
            ("on_primary/primary_fill", c.on_primary, c.primary_fill, 4.5),
            (
                "on_primary/primary_pressed",
                c.on_primary,
                c.primary_pressed,
                4.5,
            ),
            // Tonal and text buttons.
            ("primary/surface_pressed", c.primary, c.surface_pressed, 4.5),
            ("primary/surface", c.primary, c.surface, 4.5),
            // Text buttons and captions straight on the page background.
            ("primary/background", c.primary, c.background, 4.5),
            (
                "on_surface_muted/background",
                c.on_surface_muted,
                c.background,
                4.5,
            ),
            // Secondary text on the quiet fill is left out: the design sets it in zinc 600 there.
            // The pressed tonal label is transient, so it takes the 3:1 of large text.
            ("primary/outline", c.primary, c.outline, 3.0),
            ("danger/surface", c.danger, c.surface, 4.5),
        ];
        for (name, fg, bg, min) in pairs {
            let ratio = contrast(fg, bg);
            assert!(ratio >= min, "dark={dark} {name}: {ratio:.2} < {min}");
        }
    }
}

#[test]
fn type_scale_matches_the_spec() {
    let t = default_theme(false);
    // Size, line height in dp and weight.
    let scale = t.type_scale;
    for (role, size, line, weight) in [
        (TypeRole::Title, 20.0, 26.0, 600),
        (TypeRole::Headline, 16.0, 22.0, 600),
        (TypeRole::Body, 16.0, 24.0, 400),
        (TypeRole::Label, 15.0, 20.0, 500),
        (TypeRole::Caption, 13.0, 18.0, 400),
    ] {
        let style = scale.get(role);
        assert_eq!(style.size, size, "{role:?}");
        assert_eq!(style.line_height, line / size, "{role:?}");
        assert_eq!(style.weight, weight, "{role:?}");
    }
    assert_eq!(
        (t.space.xs, t.space.s, t.space.m, t.space.l, t.space.xl),
        (4.0, 8.0, 12.0, 16.0, 24.0)
    );
    assert_eq!(
        (t.radius.s, t.radius.m, t.radius.l, t.radius.full),
        (8.0, 12.0, 16.0, 999.0)
    );
    assert_ne!(default_theme(false).colors, default_theme(true).colors);
}

#[test]
fn button_press_color_and_tap() {
    let taps = Rc::new(Cell::new(0));
    let t = taps.clone();
    let mut app = App::new(painter(), move || {
        column((button(|| "Go".to_string()).on_tap(move || t.set(t.get() + 1)),))
    });
    app.set_viewport(400, 800, 1.0);
    let c = default_theme(false).colors;
    let at = |p: Rgba| to_linear_premul(p);
    assert_eq!(quad_fills(&mut app), vec![at(c.primary)]);

    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, 200.0, 24.0, 0));
    assert_eq!(quad_fills(&mut app), vec![at(c.primary_pressed)]);
    assert_eq!(taps.get(), 0);

    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, 200.0, 24.0, 0));
    assert_eq!(taps.get(), 1);
    assert_eq!(quad_fills(&mut app), vec![at(c.primary)]);

    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, 200.0, 24.0, 0));
    app.pointer(PointerEvent::cancel(0));
    assert_eq!(taps.get(), 1);
    assert_eq!(quad_fills(&mut app), vec![at(c.primary)]);
}

#[test]
fn button_variants_use_their_containers() {
    for (variant, rest, pressed) in [
        (
            ButtonVariant::Tonal,
            Some(default_theme(false).colors.surface),
            default_theme(false).colors.outline,
        ),
        (
            ButtonVariant::Plain,
            None,
            default_theme(false).colors.surface_pressed,
        ),
    ] {
        let mut app = App::new(painter(), move || {
            column((button(|| "Go".to_string()).variant(variant),))
        });
        app.set_viewport(400, 800, 1.0);
        let fills = |app: &mut App| {
            let f = app.frame(0).expect("frame");
            testing::instances(&f.scene)
                .quads
                .iter()
                .map(|q| q.fill)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            fills(&mut app),
            rest.map(to_linear_premul).into_iter().collect::<Vec<_>>()
        );
        app.pointer(PointerEvent::touch(PointerPhase::Down, 0, 200.0, 24.0, 0));
        assert_eq!(fills(&mut app), vec![to_linear_premul(pressed)]);
    }
}

#[test]
fn dark_theme_switch_changes_colors_without_rebuild() {
    let builds = Rc::new(Cell::new(0));
    let b = builds.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            column((button(|| "Go".to_string()), text(|| "Hello".to_string())))
                .background(ColorRole::Background)
                .build(cx)
        }
    });
    app.set_viewport(400, 800, 1.0);
    let light = default_theme(false).colors;
    let dark = default_theme(true).colors;
    let frame = app.frame(0).expect("frame");
    assert_eq!(frame.clear, light.background);
    let fills: Vec<_> = testing::instances(&frame.scene)
        .quads
        .iter()
        .map(|q| q.fill)
        .collect();
    // The background is the clear colour with nothing under it: no quad (`set_clear_color`).
    assert_eq!(fills, vec![to_linear_premul(light.primary_fill)]);
    let glyph_light = testing::instances(&frame.scene)
        .glyphs
        .last()
        .expect("glyphs")
        .color;
    assert_eq!(glyph_light, to_linear_premul(light.on_surface));

    app.set_system_dark(true);
    let frame = app.frame(0).expect("repaint");
    assert_eq!(frame.clear, dark.background);
    let fills: Vec<_> = testing::instances(&frame.scene)
        .quads
        .iter()
        .map(|q| q.fill)
        .collect();
    assert_eq!(fills, vec![to_linear_premul(dark.primary_fill)]);
    let glyph_dark = testing::instances(&frame.scene)
        .glyphs
        .last()
        .expect("glyphs")
        .color;
    assert_eq!(glyph_dark, to_linear_premul(dark.on_surface));
    assert_eq!(builds.get(), 1, "the tree was not rebuilt");
}

#[test]
fn a_button_is_as_tall_as_the_control_height() {
    let slot = Slot::default();
    let s = slot.clone();
    let mut app = App::new(painter(), move || {
        column((probe(button(|| "Go".to_string()), &s),))
    });
    app.set_viewport(400, 800, 2.0);
    app.frame(0).expect("frame");
    let f = frame_of(&app, &slot);
    assert_eq!(f.h, 44.0, "dp, whatever the scale");
    assert!(f.w >= 32.0, "padding l on both sides");
}

#[test]
fn card_has_a_line_and_a_radius() {
    let mut app = App::new(painter(), || card((text(|| "Hi".to_string()),)));
    app.set_viewport(400, 800, 1.0);
    let frame = app.frame(0).expect("frame");
    let inst = testing::instances(&frame.scene);
    assert!(inst.shadows.is_empty(), "a card casts no shadow");
    assert_eq!(inst.quads.len(), 1);
    assert_eq!(inst.quads[0].radii, [16.0; 4]);
    assert_eq!(
        inst.quads[0].fill,
        to_linear_premul(default_theme(false).colors.surface)
    );
    assert_eq!(inst.quads[0].border_width, 1.0);
    assert_eq!(
        inst.quads[0].border,
        to_linear_premul(default_theme(false).colors.separator)
    );
}

#[test]
fn text_max_lines_ellipsis() {
    let long = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu".to_string();
    let heights = [None, Some(1), Some(2)].map(|max| {
        let slot = Slot::default();
        let s = slot.clone();
        let l = long.clone();
        let mut app = App::new(painter(), move || {
            column((probe(
                match max {
                    Some(n) => text(move || l.clone()).max_lines(n),
                    None => text(move || l.clone()),
                },
                &s,
            ),))
        });
        app.set_viewport(120, 800, 1.0);
        app.frame(0).expect("frame");
        frame_of(&app, &slot).h
    });
    let line = 24.0;
    assert!((heights[1] - line).abs() < 0.5, "one line: {}", heights[1]);
    assert!(
        (heights[2] - 2.0 * line).abs() < 0.5,
        "two lines: {}",
        heights[2]
    );
    assert!(
        heights[0] > heights[2],
        "uncapped wraps further: {}",
        heights[0]
    );
}

#[test]
fn row_and_column_children_tuple_and_vec() {
    let order = Rc::new(Cell::new(0));
    let slots: Vec<Slot> = (0..3).map(|_| Slot::default()).collect();
    let (a, b, c) = (slots[0].clone(), slots[1].clone(), slots[2].clone());
    let mut app = App::new(painter(), move || {
        let o = order.clone();
        let tracked = move |cx: &mut BuildCx| {
            o.set(o.get() + 1);
            text(|| "x".to_string()).build(cx)
        };
        row((
            probe(tracked, &a),
            probe(spacer(), &b),
            probe(divider(), &c),
        ))
    });
    app.set_viewport(300, 200, 1.0);
    app.frame(0).expect("frame");
    let (fa, fb, fc) = (
        frame_of(&app, &slots[0]),
        frame_of(&app, &slots[1]),
        frame_of(&app, &slots[2]),
    );
    assert!(
        fa.x < fb.x + 0.01 && fb.x <= fc.x,
        "in order: {fa:?} {fb:?} {fc:?}"
    );
    assert!(fb.w > 100.0, "the spacer takes the free space: {fb:?}");
    assert_eq!(fc.w, 0.0);

    let slot = Slot::default();
    let s = slot.clone();
    let mut app = App::new(painter(), move || {
        column((probe(
            column(
                (0..4)
                    .map(|i| text(move || format!("row {i}")))
                    .collect::<Vec<_>>(),
            )
            .gap(8.0),
            &s,
        ),))
    });
    app.set_viewport(300, 600, 1.0);
    app.frame(0).expect("frame");
    let f = frame_of(&app, &slot);
    assert!((f.h - (4.0 * 24.0 + 3.0 * 8.0)).abs() < 0.5, "{f:?}");
}

#[test]
fn divider_is_one_dp_in_the_separator_color() {
    let slot = Slot::default();
    let s = slot.clone();
    let mut app = App::new(painter(), move || column((probe(divider(), &s),)));
    app.set_viewport(300, 200, 2.0);
    let fills = quad_fills(&mut app);
    assert_eq!(
        fills,
        vec![to_linear_premul(default_theme(false).colors.separator)]
    );
    assert_eq!(frame_of(&app, &slot).h, 1.0);
}

/// The label would be cut to "…" if the button were narrower than its content.
#[test]
fn button_in_a_row_with_a_spacer_keeps_its_content_width() {
    let alone = Slot::default();
    let in_row = Slot::default();
    let (a, r) = (alone.clone(), in_row.clone());
    let mut app = App::new(painter(), move || {
        column((
            row((probe(button(|| "+1".to_string()), &a),)),
            row((
                text(|| "0".to_string()).style(TypeRole::Title),
                spacer(),
                probe(button(|| "+1".to_string()), &r),
                button(|| "Reset".to_string()),
            )),
        ))
    });
    app.set_viewport(1080, 2400, 2.75);
    app.frame(0).expect("frame");
    let (alone, in_row) = (frame_of(&app, &alone), frame_of(&app, &in_row));
    assert!(
        (in_row.w - alone.w).abs() < 0.01,
        "a row with free space must not shrink the button: {} vs {}",
        in_row.w,
        alone.w
    );
}

/// Two glyphs for "+1", not an ellipsis.
#[test]
fn snug_button_label_is_not_ellipsised() {
    let mut bad = Vec::new();
    for scale in [1.0, 1.5, 2.0, 2.625, 2.75, 3.0, 3.5] {
        for font_scale in [0.85, 1.0, 1.1, 1.15, 1.3, 2.0] {
            let mut app = App::new(painter(), || row((button(|| "+1".to_string()),)));
            app.set_viewport(1080, 2400, scale);
            app.set_font_scale(font_scale);
            let frame = app.frame(0).expect("frame");
            if testing::instances(&frame.scene).glyphs.len() != 2 {
                bad.push((scale, font_scale));
            }
        }
    }
    assert!(bad.is_empty(), "ellipsised at (scale, font scale): {bad:?}");
}

#[test]
fn padding_xy_sets_sides_and_ends_separately() {
    let slot = Slot::default();
    let s = slot.clone();
    let mut app = App::new(painter(), move || {
        column((probe(
            row((probe(spacer(), &s),)).padding_xy(16.0, 4.0),
            &Slot::default(),
        ),))
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let inner = frame_of(&app, &slot);
    assert_eq!((inner.x, inner.y), (16.0, 4.0));
}

mod fields;

mod accent_roles;

pub(crate) mod accessibility;

mod keys;

mod accent_contrast;
mod aspect;
mod at_rest;
mod avatar;
mod builder_debug;
mod builtins;
mod checkbox;
mod chip;
mod control_tokens;
mod controls;
mod danger;
mod density;
mod dialog;
mod dialog_island;
mod dialog_motion;
mod dialog_slide;
mod edit_filter;
mod env;
mod form;
mod grouped_list;
mod hover;
mod icons;
mod illustration;
mod image_heap;
mod image_view;
mod inherited;
mod island_heap;
mod legible;
mod levels;
mod list_accessibility;
mod look;
mod progress;
mod radio;
mod raised_shadow;
mod search_field;
mod segmented;
mod sidebar;
mod slider;
mod snackbar;
mod snackbar_text;
mod soft;
mod surfaces;
mod switch;
mod tab_bar;
mod target_reach;
mod theme_builders;
mod theme_override;
mod wcag_ratio;
mod width_layout;
mod widths;
