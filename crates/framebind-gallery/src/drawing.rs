//! The Drawing page: a line chart and shapes on a canvas, a layout by width class, a theme override
//! and the bundled icons.
//!
//! The paint callbacks read the theme, so a theme switch repaints them without a rebuild.

use framebind_core::{
    BuildCx, Dimension, ElementId, IconData, LayoutStyle, PaintRect, Rgba, Role, Semantics,
    ShadowStyle, Signal, View, WidthClass, signal,
};
use framebind_widgets::{
    ButtonVariant, ColorRole, Flex, LookInput, RADIUS, SPACE, Theme, TypeRole, button, card,
    column, default_theme, icons, row, scroll_view, text, theme_override, width_layout,
};

use crate::{Gallery, card_header, hide_from_readers, top_bar};

pub(crate) const POINTS: usize = 12;
const CHART_H: f32 = 160.0;
/// The least width of the axis labels, in dp.
const AXIS_W: f32 = 28.0;
/// Between an axis label and the plot, in dp.
const AXIS_GAP: f32 = 4.0;
/// A data point's diameter, in dp.
pub(crate) const DOT: f32 = 7.0;
const TILE: f32 = 64.0;

pub(crate) fn screen(g: Gallery) -> impl View {
    column((
        top_bar(g, "Drawing"),
        scroll_view((column((
            chart_card(),
            shapes_card(),
            layout_card(),
            override_card(),
            icons_card(),
        ))
        .gap(SPACE.m)
        .padding(SPACE.l),))
        .under_bars(),
    ))
    .grow(1.0)
}

/// The chart's values for `seed`, each in 0..=1. The same seed gives the same values.
pub(crate) fn series(seed: u32) -> [f32; POINTS] {
    let mut state = seed.wrapping_mul(0x9E37_79B9).wrapping_add(0x7F4A_7C15);
    let mut values = [0.0; POINTS];
    for v in &mut values {
        // xorshift32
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

/// The plot's box `[x, y, w, h]` in a canvas of `size`, for axis labels `label_w` wide and `line_h`
/// tall. It is inset by a dot's radius, so a dot on its edge is drawn whole.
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

/// The line chart. To a screen reader it is an image named by its lowest and highest values.
fn chart(seed: Signal<u32>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let dark = cx.env().dark;
        let style = LayoutStyle {
            height: Dimension::Dp(CHART_H),
            shrink: 0.0,
            ..LayoutStyle::default()
        };
        let c = cx.canvas(style, move |p| {
            let t = default_theme(dark.get());
            let colors = t.colors;
            let values = series(seed.get());
            let (w, h) = p.size();
            let caption = t.type_scale.get(TypeRole::Caption).text_style();
            let (high_w, line_h) = p.measure_text("1.0", &caption);
            let (low_w, _) = p.measure_text("0.0", &caption);
            let [x0, y0, pw, ph] = plot((w, h), high_w.max(low_w), line_h);
            for i in 0..=4 {
                let y = y0 + ph * i as f32 / 4.0;
                p.line((x0, y), (x0 + pw, y), 1.0, colors.outline);
            }
            let end = x0 - AXIS_GAP;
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

/// `shape` with its name below. The drawing is hidden from screen readers, which read the name.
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
            let colors = default_theme(dark.get()).colors;
            let (w, h) = p.size();
            let all = PaintRect::new(0.0, 0.0, w, h);
            match shape {
                Shape::Filled => p.fill_rect(all, [RADIUS.m; 4], colors.primary),
                Shape::Stroked => p.stroke_rect(all, [RADIUS.m; 4], 2.0, colors.primary),
                Shape::Shadowed => {
                    // Inset, since the canvas clips the shadow to its box.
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
                    p.with_clip(PaintRect::new(0.0, 0.0, w, h / 2.0), |p| {
                        p.fill_rect(all, [w / 2.0; 4], colors.primary);
                    });
                    p.line((0.0, h / 2.0), (w, h / 2.0), 2.0, colors.outline);
                }
            }
        });
        hide_from_readers(cx, c);
        c
    }
}

/// The sizes in dp that every icon is shown at, with the colour of each.
pub(crate) const ICON_SIZES: [(f32, ColorRole); 2] =
    [(24.0, ColorRole::OnSurface), (32.0, ColorRole::Primary)];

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

/// `icon`, named for screen readers by its Lucide name.
fn icon_tile(icon: IconData, size: f32, role: ColorRole) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let dark = cx.env().dark;
        let e = cx.icon(icon, size, move || {
            default_theme(dark.get()).colors.get(role)
        });
        cx.bind_semantics(e, move || Semantics {
            role: Role::Image,
            label: Some(icon.name.to_owned()),
            ..Semantics::default()
        });
        e
    }
}

pub(crate) const PANELS: [&str; 2] = ["Notes", "Secrets"];

pub(crate) fn class_line(class: WidthClass) -> &'static str {
    match class {
        WidthClass::Compact => "Compact width: one column",
        WidthClass::Medium => "Medium width: two columns",
        WidthClass::Expanded => "Expanded width: two columns",
        WidthClass::Large => "Large width: two columns",
        WidthClass::ExtraLarge => "Extra-large width: two columns",
        _ => "Wider: two columns",
    }
}

/// A 16:9 box, and two panels that stack in a compact window and sit side by side in a wider one.
fn layout_card() -> impl View {
    card((
        card_header("Layout", "aspect ratio and width classes"),
        column((text("16:9")
            .style(TypeRole::Caption)
            .color(ColorRole::OnSurfaceMuted),))
        .aspect_ratio(16.0 / 9.0)
        .padding(SPACE.s)
        .radius(RADIUS.m)
        .background(ColorRole::Fill),
        width_layout(|class| {
            let panels = (layout_panel(PANELS[0]), layout_panel(PANELS[1]));
            let panels = if class >= WidthClass::Medium {
                row(panels)
            } else {
                column(panels)
            };
            column((
                text(class_line(class)).color(ColorRole::OnSurfaceMuted),
                panels.gap(SPACE.s),
            ))
            .gap(SPACE.s)
        }),
    ))
    .gap(SPACE.s)
}

fn layout_panel(name: &'static str) -> Flex {
    column((text(name),))
        .padding(SPACE.m)
        .radius(RADIUS.m)
        .background(ColorRole::Fill)
        .grow(1.0)
}

pub(crate) const OVERRIDE_BUTTONS: [&str; 2] = ["Look's theme", "Own theme"];

/// A button in the look's theme beside one under a `theme_override`.
fn override_card() -> impl View {
    card((
        card_header("Theme override", "one button in a theme of its own"),
        row((
            button(OVERRIDE_BUTTONS[0]),
            theme_override(ink_buttons, button(OVERRIDE_BUTTONS[1])),
        ))
        .gap(SPACE.s),
    ))
    .gap(SPACE.s)
}

/// Fills buttons in the text colour and labels them in the surface colour.
fn ink_buttons(_: LookInput, base: Theme) -> Theme {
    let mut themed = base;
    themed.colors = base
        .colors
        .with_role(ColorRole::PrimaryFill, base.colors.on_surface)
        .with_role(ColorRole::OnPrimary, base.colors.surface);
    themed
}
