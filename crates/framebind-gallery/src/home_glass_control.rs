//! The glass controls on the Glass home screen: the material, the transparency, and a sample to
//! judge them by. They act on every glass surface of the app and last until it restarts.
//!
//! The slider runs from tinted (0 %) to clear (100 %), the reverse of [`GlassLevel::fraction`].
//! While a system setting keeps the look from drawing glass, the controls are disabled and a line
//! says why.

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

pub(crate) const GLASS_MATERIALS: [(GlassMaterial, &str); 3] = [
    (GlassMaterial::Regular, "Regular"),
    (GlassMaterial::Clear, "Clear"),
    (GlassMaterial::Blur, "Blur"),
];

const SAMPLE_H: f32 = 112.0;

impl Gallery {
    /// The place of the app's glass material in [`GLASS_MATERIALS`].
    pub(crate) fn glass_choice(self) -> usize {
        let now = self.env.glass_material.get();
        GLASS_MATERIALS
            .iter()
            .position(|(m, _)| *m == now)
            .unwrap_or(0)
    }

    pub(crate) fn choose_glass(self, index: usize) {
        if let Some((material, _)) = GLASS_MATERIALS.get(index)
            && self.env.glass_material.get_untracked() != *material
        {
            self.env.glass_material.set(*material);
        }
    }

    /// From 0 (the most tinted) to 1 (the clearest).
    pub(crate) fn transparency(self) -> f32 {
        1.0 - self.env.glass_level.get().fraction()
    }

    /// An equal write would rerun every glass binding, so only a changed level is written.
    pub(crate) fn set_transparency(self, transparency: f32) {
        let level = GlassLevel::from_fraction(1.0 - transparency);
        if self.env.glass_level_override.get_untracked() != Some(level) {
            self.env.glass_level_override.set(Some(level));
        }
    }

    /// Goes back to the system's glass level.
    pub(crate) fn reset_transparency(self) {
        if self.env.glass_level_override.get_untracked().is_some() {
            self.env.glass_level_override.set(None);
        }
    }

    /// The system setting that keeps the look from drawing glass, or `None`.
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

pub(crate) fn percent(transparency: f32) -> String {
    format!("{} %", (transparency.clamp(0.0, 1.0) * 100.0).round())
}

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

fn material_control(g: Gallery) -> Segmented {
    segmented(GLASS_MATERIALS.map(|(_, name)| segment(name)))
        .selected(move || g.glass_choice())
        .on_change(move |i| g.choose_glass(i))
        .label("Glass material")
}

/// A glass bar and two floating glass buttons over bands of colour and text.
fn sample(g: Gallery) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let source = theme_source(cx);
        let e = cx.element();
        cx.bind_layout(e, || LayoutStyle {
            height: Dimension::Dp(SAMPLE_H),
            shrink: 0.0,
            justify: Justify::Center,
            // The bar hugs its words, which keeps it clear of the buttons at the bottom end.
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
