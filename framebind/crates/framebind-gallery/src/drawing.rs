//! The Drawing page: custom-drawn widgets on the canvas element. A line chart fed by a signal,
//! with a button that changes its data (a repaint, never a relayout), a row of shapes: filled,
//! stroked, shadowed and clipped, and the bundled icons, at two sizes in two colour roles.
//!
//! Every colour is resolved from the theme inside the paint callbacks and the icons' colour
//! bindings, so a theme switch repaints them, and nothing in them allocates: the chart's
//! points live on the stack and its labels are fixed strings.

use framebind_core::{
    BuildCx, Dimension, ElementId, IconData, LayoutStyle, PaintRect, Rgba, Role, Semantics,
    ShadowStyle, Signal, View, signal,
};
use framebind_widgets::{
    ButtonVariant, ColorRole, RADIUS, SPACE, TypeRole, button, card, column, icons, row,
    scroll_view, text, theme,
};

use crate::{Gallery, card_header, top_bar};

/// The chart's data points.
pub(crate) const POINTS: usize = 12;
/// The chart's height, in dp.
const CHART_H: f32 = 160.0;
/// The least space the axis labels take on the chart's left, in dp.
const AXIS_W: f32 = 28.0;
/// The space between an axis label's right end and the plot, in dp.
const AXIS_GAP: f32 = 4.0;
/// The diameter of the dot on each data point, in dp.
pub(crate) const DOT: f32 = 7.0;
/// A shape tile's side, in dp.
const TILE: f32 = 64.0;

/// Runs in the screen's own scope.
pub(crate) fn screen(g: Gallery) -> impl View {
    column((
        top_bar(g, "Drawing"),
        scroll_view((column((chart_card(), shapes_card(), icons_card()))
            .gap(SPACE.m)
            .padding(SPACE.l),)),
    ))
    .grow(1.0)
}

/// The chart's values for data set `seed`, each in 0..=1: the same seed gives the same values.
pub(crate) fn series(seed: u32) -> [f32; POINTS] {
    let mut state = seed.wrapping_mul(0x9E37_79B9).wrapping_add(0x7F4A_7C15);
    let mut values = [0.0; POINTS];
    for v in &mut values {
        // xorshift32: cheap and deterministic, so tests know what is drawn.
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *v = (state % 1_000) as f32 / 999.0;
    }
    values
}

fn chart_card() -> impl View {
    let seed = signal(1_u32);
    card((
        card_header("Line chart", "a canvas fed by a signal"),
        chart(seed),
        button("New data")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || seed.set(seed.get_untracked().wrapping_add(1))),
    ))
    .gap(SPACE.s)
}

/// The plot's box `[x, y, w, h]` in a chart canvas of `size` dp whose widest axis label is
/// `label_w` dp and whose label lines are `line_h` dp tall: right of the labels, half a label
/// line (at least a dot's radius) in from the top and bottom, and a dot's radius in from the
/// right, so a dot at any edge of it (the last point, a value of 0 or 1) is drawn whole.
pub(crate) fn plot(size: (f32, f32), label_w: f32, line_h: f32) -> [f32; 4] {
    let (w, h) = size;
    let x0 = (label_w + AXIS_GAP).max(AXIS_W);
    let y0 = (line_h / 2.0).max(DOT / 2.0);
    [
        x0,
        y0,
        (w - x0 - DOT / 2.0).max(0.0),
        (h - 2.0 * y0).max(0.0),
    ]
}

/// The chart of `series(seed)`: grid lines, the values as a line with a dot on each, and the
/// axis labels, right-aligned against the plot. To screen readers it is an image named by its
/// highest and lowest values.
fn chart(seed: Signal<u32>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let dark = cx.env().dark;
        let style = LayoutStyle {
            height: Dimension::Dp(CHART_H),
            shrink: 0.0,
            ..LayoutStyle::default()
        };
        let c = cx.canvas(style, move |p| {
            let t = theme(dark.get());
            let colors = t.colors;
            let values = series(seed.get());
            let (w, h) = p.size();
            let caption = t.type_scale.get(TypeRole::Caption).text_style();
            // The labels' size, in dp: text grows with the user's font scale.
            let (high_w, line_h) = p.measure_text("1.0", &caption);
            let (low_w, _) = p.measure_text("0.0", &caption);
            // The plot sits right of the labels (wider with a larger font scale), half a label
            // line in from the top and bottom, and a dot's radius in from the right, so the
            // dots at its edges (the last point, a value of 0 or 1) are drawn whole inside the
            // canvas's clip.
            let [x0, y0, pw, ph] = plot((w, h), high_w.max(low_w), line_h);
            for i in 0..=4 {
                let y = y0 + ph * i as f32 / 4.0;
                p.line((x0, y), (x0 + pw, y), 1.0, colors.outline);
            }
            // Right-aligned, ending a gap left of the plot.
            let end = x0 - AXIS_GAP;
            // Each centred on its grid line.
            p.text(
                "1.0",
                (end - high_w, y0 - line_h / 2.0),
                &caption,
                colors.on_surface_muted,
            );
            p.text(
                "0.0",
                (end - low_w, y0 + ph - line_h / 2.0),
                &caption,
                colors.on_surface_muted,
            );
            let step = pw / (POINTS - 1) as f32;
            let mut points = [(0.0, 0.0); POINTS];
            for (i, (pt, v)) in points.iter_mut().zip(values).enumerate() {
                *pt = (x0 + step * i as f32, y0 + ph * (1.0 - v));
            }
            p.polyline(&points, 2.5, colors.primary);
            for &pt in &points {
                // A zero-length line is a dot as wide as the line.
                p.line(pt, pt, DOT, colors.primary);
            }
        });
        cx.bind_semantics(c, move || {
            let values = series(seed.get());
            let high = values.iter().copied().fold(0.0_f32, f32::max);
            let low = values.iter().copied().fold(1.0_f32, f32::min);
            Semantics {
                role: Role::Image,
                label: Some(format!(
                    "Line chart, {POINTS} points from {low:.2} to {high:.2}"
                )),
                ..Semantics::default()
            }
        });
        c
    }
}

fn shapes_card() -> impl View {
    card((
        card_header("Shapes", "painter primitives"),
        row((
            tile("Filled", Shape::Filled),
            tile("Stroked", Shape::Stroked),
            tile("Shadowed", Shape::Shadowed),
            tile("Clipped", Shape::Clipped),
        ))
        .gap(SPACE.s),
    ))
    .gap(SPACE.s)
}

#[derive(Clone, Copy)]
enum Shape {
    Filled,
    Stroked,
    Shadowed,
    Clipped,
}

/// A `TILE` dp square drawn as `shape`, with its name under it. The name tells screen readers
/// what the drawing shows, so the drawing itself is hidden from them.
fn tile(name: &'static str, shape: Shape) -> impl View {
    column((
        shape_canvas(shape),
        text(name)
            .style(TypeRole::Caption)
            .color(ColorRole::OnSurfaceMuted),
    ))
    .gap(SPACE.xs)
    .grow(1.0)
}

fn shape_canvas(shape: Shape) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let dark = cx.env().dark;
        let style = LayoutStyle {
            width: Dimension::Dp(TILE),
            height: Dimension::Dp(TILE),
            shrink: 0.0,
            ..LayoutStyle::default()
        };
        let c = cx.canvas(style, move |p| {
            let colors = theme(dark.get()).colors;
            let (w, h) = p.size();
            let all = PaintRect::new(0.0, 0.0, w, h);
            match shape {
                Shape::Filled => p.fill_rect(all, [RADIUS.m; 4], colors.primary),
                Shape::Stroked => p.stroke_rect(all, [RADIUS.m; 4], 2.0, colors.primary),
                Shape::Shadowed => {
                    // Inset, so the shadow shows inside the tile's box (the canvas clips to it).
                    let inner = PaintRect::new(6.0, 4.0, w - 12.0, h - 14.0);
                    let shade = ShadowStyle::new(
                        3.0,
                        3.0,
                        Rgba(0, 0, 0, if dark.get() { 160 } else { 70 }),
                    );
                    p.shadow(inner, RADIUS.m, shade);
                    p.fill_rect(inner, [RADIUS.m; 4], colors.surface);
                    p.stroke_rect(inner, [RADIUS.m; 4], 1.0, colors.outline);
                }
                Shape::Clipped => {
                    // A circle cut to its top half, with the cut edge drawn.
                    p.with_clip(PaintRect::new(0.0, 0.0, w, h / 2.0), |p| {
                        p.fill_rect(all, [w / 2.0; 4], colors.primary);
                    });
                    p.line((0.0, h / 2.0), (w, h / 2.0), 2.0, colors.outline);
                }
            }
        });
        cx.bind_semantics(c, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        c
    }
}

/// The sizes the Icons card shows every bundled icon at, in dp, each in its own colour role.
pub(crate) const ICON_SIZES: [(f32, ColorRole); 2] =
    [(24.0, ColorRole::OnSurface), (32.0, ColorRole::Primary)];

/// Every bundled icon, once per size of [`ICON_SIZES`], in rows that wrap.
fn icons_card() -> impl View {
    let grid = |(size, role): (f32, ColorRole)| {
        row(icons::ALL
            .iter()
            .map(|&i| icon_tile(i, size, role))
            .collect::<Vec<_>>())
        .wrap()
        .gap(SPACE.s)
    };
    card((
        card_header("Icons", "the bundled Lucide set"),
        grid(ICON_SIZES[0]),
        grid(ICON_SIZES[1]),
    ))
    .gap(SPACE.m)
}

/// `icon` at `size` dp in `role`, named for screen readers by its Lucide name.
fn icon_tile(icon: IconData, size: f32, role: ColorRole) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let dark = cx.env().dark;
        let e = cx.icon(icon, size, move || theme(dark.get()).colors.get(role));
        cx.bind_semantics(e, move || Semantics {
            role: Role::Image,
            label: Some(icon.name.to_owned()),
            ..Semantics::default()
        });
        e
    }
}
