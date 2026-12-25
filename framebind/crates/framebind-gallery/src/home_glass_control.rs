//! The glass controls of the Glass home screen's Appearance group: the material (Regular, Clear,
//! Blur), the Transparency slider with its percentage and a "Default" button that resets it, and
//! a still sample: a glass bar and two floating glass buttons over colours and text, one that
//! adds one to the counter and one that shows a glass snackbar. Both choices act on every glass surface
//! of the app at once, through `Env::glass_material` and `Env::glass_level_override`, and last
//! as long as the app runs.
//!
//! The slider reads 100 % at the clearest end and 0 % at the most tinted, the reverse of
//! [`GlassLevel::fraction`]. Under Reduce Transparency, Increase Contrast or power saving the
//! look draws no see-through glass, so the controls are disabled and a line says why.

use framebind_core::{
    Align, BuildCx, Dimension, ElementId, GlassLevel, GlassMaterial, Justify, LayoutStyle, Offsets,
    PaintRect, Position, View, memo,
};
use framebind_widgets::{
    ButtonVariant, ColorRole, Flex, MaterialRole, RADIUS, SPACE, Segmented, TypeRole, button,
    column, icon_button, icons, row, segment, segmented, show_snackbar, show_when, slider, text,
    theme_source,
};

use crate::Gallery;

/// The materials in the order the segmented control shows them.
pub(crate) const GLASS_MATERIALS: [(GlassMaterial, &str); 3] = [
    (GlassMaterial::Regular, "Regular"),
    (GlassMaterial::Clear, "Clear"),
    (GlassMaterial::Blur, "Blur"),
];

/// The sample's height, in dp.
const SAMPLE_H: f32 = 112.0;

impl Gallery {
    /// The place of the app's glass material in [`GLASS_MATERIALS`], tracked.
    pub(crate) fn glass_choice(self) -> usize {
        let now = self.env.glass_material.get();
        GLASS_MATERIALS
            .iter()
            .position(|(m, _)| *m == now)
            .unwrap_or(0)
    }

    /// Chooses the `index`th of [`GLASS_MATERIALS`] for the whole app; an index past the end, or
    /// the material already chosen, changes nothing.
    pub(crate) fn choose_glass(self, index: usize) {
        if let Some((material, _)) = GLASS_MATERIALS.get(index)
            && self.env.glass_material.get_untracked() != *material
        {
            self.env.glass_material.set(*material);
        }
    }

    /// The app's transparency, 0 (the most tinted) to 1 (the clearest), tracked.
    pub(crate) fn transparency(self) -> f32 {
        1.0 - self.env.glass_level.get().fraction()
    }

    /// Sets the app's glass level from a transparency of 0 to 1. Written only when the level
    /// changes: an equal write would rerun every glass binding for nothing.
    pub(crate) fn set_transparency(self, transparency: f32) {
        let level = GlassLevel::from_fraction(1.0 - transparency);
        if self.env.glass_level_override.get_untracked() != Some(level) {
            self.env.glass_level_override.set(Some(level));
        }
    }

    /// Gives the glass level back to the default (the system's), when the app set one.
    pub(crate) fn reset_transparency(self) {
        if self.env.glass_level_override.get_untracked().is_some() {
            self.env.glass_level_override.set(None);
        }
    }

    /// Why the glass controls have no effect now, tracked: the display setting that makes the
    /// look draw no see-through glass, or `None` while they work.
    pub(crate) fn glass_blocked(self) -> Option<&'static str> {
        if self.env.reduce_transparency.get() {
            Some("Reduce Transparency is on in the system's settings, so glass is frosted.")
        } else if self.env.increase_contrast.get() {
            Some("Increase Contrast is on in the system's settings, so surfaces are solid.")
        } else if self.env.power_saving.get() {
            Some("Power saving is on, so surfaces are solid.")
        } else {
            None
        }
    }
}

/// The transparency as the percentage shown beside the slider, "62 %".
pub(crate) fn percent(transparency: f32) -> String {
    format!("{} %", (transparency.clamp(0.0, 1.0) * 100.0).round())
}

/// The glass controls: the material, the Transparency slider with its percentage and Default, the
/// line that says why they are disabled, and the sample.
pub(crate) fn glass_controls(g: Gallery) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let open = memo(move || g.glass_blocked().is_none());
        column((
            text("Glass").style(TypeRole::Label),
            material_control(g).enabled(open),
            row((
                column((text("Transparency").style(TypeRole::Body),)).grow(1.0),
                text(move || percent(g.transparency()))
                    .style(TypeRole::Body)
                    .color(ColorRole::OnSurfaceMuted),
                button("Default")
                    .variant(ButtonVariant::Tonal)
                    .enabled(open)
                    .on_tap(move || g.reset_transparency()),
            ))
            .align(Align::Center)
            .gap(SPACE.s),
            slider("Transparency")
                .range(0.0, 1.0)
                .value(move || g.transparency())
                .value_text(percent)
                .enabled(open)
                .on_change(move |v| g.set_transparency(v)),
            show_when(
                move || g.glass_blocked().is_some(),
                move || {
                    text(move || g.glass_blocked().unwrap_or_default().to_string())
                        .style(TypeRole::Caption)
                        .color(ColorRole::OnSurfaceMuted)
                },
            ),
            sample(g),
        ))
        .gap(SPACE.m)
        .build(cx)
    }
}

/// The material choice: a segment for each of [`GLASS_MATERIALS`], the chosen one selected.
fn material_control(g: Gallery) -> Segmented {
    segmented(GLASS_MATERIALS.map(|(_, name)| segment(name)))
        .selected(move || g.glass_choice())
        .on_change(move |i| g.choose_glass(i))
        .label("Glass material")
}

/// The sample: bands of the look's tile colours with lines of text on them, and over them a
/// bar of the look's bar material and two floating buttons of its floating material, so the
/// material and the level can be judged. Screen readers read the bar's words and the buttons.
fn sample(g: Gallery) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let source = theme_source(cx);
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            height: Dimension::Dp(SAMPLE_H),
            shrink: 0.0,
            justify: Justify::Center,
            // The bar hugs its words, so the floating buttons at the bottom end lie over the
            // colours, clear of the bar; at a phone's width they are clear of both lines of text
            // too (in a 320 dp window the second line reaches under the first button).
            align_items: Align::Start,
            padding: framebind_core::Edges::all(SPACE.l),
            ..LayoutStyle::default()
        });
        let fill = LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                top: Some(0.0),
                end: Some(0.0),
                bottom: Some(0.0),
                start: Some(0.0),
            },
            ..LayoutStyle::default()
        };
        let canvas = cx.canvas(fill, move |p| {
            let t = source.get();
            let c = t.colors;
            let (w, h) = p.size();
            let bands = [
                c.tile_blue,
                c.tile_orange,
                c.tile_purple,
                c.tile_green,
                c.tile_indigo,
            ];
            let band = w / bands.len() as f32;
            for (i, color) in bands.into_iter().enumerate() {
                let rect = PaintRect::new(band * i as f32, 0.0, band, h);
                p.fill_rect(rect, [0.0; 4], color);
            }
            let body = t.type_scale.get(TypeRole::Body).text_style();
            for (i, line) in ["Glass shows what lies under it", "Aa Bb Cc 0123456789"]
                .into_iter()
                .enumerate()
            {
                p.text(
                    line,
                    (SPACE.m, SPACE.s + i as f32 * (h - 3.0 * SPACE.s) / 1.5),
                    &body,
                    c.on_tile,
                );
            }
        });
        let bar: Flex = row((text("A glass bar").style(TypeRole::Label),))
            .padding_xy(SPACE.l, SPACE.m)
            .radius(RADIUS.l)
            .material(MaterialRole::Bar);
        let bar = bar.build(cx);
        let buttons = floating_buttons(g).build(cx);
        cx.set_children(e, &[canvas, bar, buttons]);
        e
    }
}

/// Two floating glass buttons at the sample's bottom end, over the colours beside the second line
/// of text: one more on the counter (named apart from the Counter group's "Add one") and a glass
/// snackbar.
fn floating_buttons(g: Gallery) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let corner = cx.element();
        cx.bind_layout(corner, || LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                bottom: Some(SPACE.s),
                end: Some(SPACE.s),
                ..Offsets::default()
            },
            ..LayoutStyle::default()
        });
        let buttons = row((
            icon_button(icons::PLUS, "Count one more")
                .floating()
                .on_tap(move || g.add_one()),
            icon_button(icons::INFO, "Show a glass snackbar")
                .floating()
                .on_tap(|| show_snackbar("A glass snackbar")),
        ))
        .gap(SPACE.s)
        .build(cx);
        cx.set_children(corner, &[buttons]);
        corner
    }
}
