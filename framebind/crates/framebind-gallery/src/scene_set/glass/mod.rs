//! The scenes with glass, S10 to S13 and two calibration scenes.
//!
//! Without core's `glass` feature, or on a renderer without a glass pass, a pane is drawn as its
//! solid fallback.

use framebind_core::{
    Align, BuildCx, Dimension, Edges, ElementId, GLASS_LARGE_DP, Justify, LayoutStyle, Offsets,
    Position, Signal, View, Visual,
};
use framebind_widgets::{ColorRole, Flex, TypeRole, column, text};

mod bars;
mod calibration;
mod layers;
pub(crate) mod material;
mod materials;
mod sheet;

pub(super) use bars::page as bars;
pub(super) use calibration::{rectangle, small_capsule};
pub(super) use layers::page as layers;
pub(super) use materials::page as materials;
pub(super) use sheet::page as sheet;

use material::{Material, Tier};

/// A glass surface.
#[derive(Clone, Copy)]
pub(super) struct Pane {
    pub(super) layout: LayoutStyle,
    /// The pane reaches behind the status bar and keeps its content below it.
    pub(super) behind_status_bar: bool,
    /// In dp.
    pub(super) radii: [f32; 4],
    pub(super) tier: Tier,
    pub(super) material: Signal<Material>,
    /// Drawn as a plain box in the fallback's colours, for the test that compares the two.
    pub(super) solid: bool,
}

impl Pane {
    pub(super) fn holding(self, content: impl View + 'static) -> impl View {
        move |cx: &mut BuildCx| -> ElementId {
            let (dark, safe_area) = (cx.env().dark, cx.env().safe_area);
            let content = content.build(cx);
            let e = cx.element();
            cx.set_children(e, &[content]);
            cx.bind_layout(e, move || {
                if self.behind_status_bar {
                    taller_by(self.layout, safe_area.get().top)
                } else {
                    self.layout
                }
            });
            cx.bind_visual(e, move || self.visual(dark.get(), safe_area.get().top));
            e
        }
    }

    /// What the surface draws, below a status bar of `top` dp.
    fn visual(self, dark: bool, top: f32) -> Visual {
        let glass = material::style(self.material.get(), self.tier, dark);
        let shape = Visual::default().radii(self.radii);
        if !self.solid {
            return shape.glass(glass);
        }
        // Only the sheet has no height of its own, and it is large.
        let height = match self.layout.height {
            Dimension::Dp(height) if self.behind_status_bar => height + top,
            Dimension::Dp(height) => height,
            _ => GLASS_LARGE_DP,
        };
        shape
            .shadow(material::solid_shadow(&glass, height))
            .background(glass.fallback)
            .border(glass.border)
    }
}

/// `layout` with `top` dp more at its top, kept clear of its content.
fn taller_by(mut layout: LayoutStyle, top: f32) -> LayoutStyle {
    if let Dimension::Dp(height) = layout.height {
        layout.height = Dimension::Dp(height + top);
    }
    layout.padding.top += top;
    layout
}

/// An absolute box over all of its parent.
fn fill_parent() -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(0.0),
            end: Some(0.0),
            bottom: Some(0.0),
            start: Some(0.0),
        },
        ..LayoutStyle::default()
    }
}

/// A capsule `height` dp tall at `inset`, with its content centred.
fn capsule(height: f32, inset: Offsets) -> (LayoutStyle, [f32; 4]) {
    let layout = LayoutStyle {
        position: Position::Absolute,
        inset,
        height: Dimension::Dp(height),
        align_items: Align::Center,
        justify: Justify::Center,
        ..LayoutStyle::default()
    };
    (layout, [height / 2.0; 4])
}

/// The root of a glass scene, which covers the system bars as well.
fn whole_window(children: impl framebind_widgets::Children + 'static) -> Flex {
    column(children).grow(1.0).background(ColorRole::Background)
}

fn label(content: &'static str) -> impl View {
    text(content).style(TypeRole::Label)
}

/// `layout` with `padding` dp on every side.
fn padded(layout: LayoutStyle, padding: f32) -> LayoutStyle {
    LayoutStyle {
        padding: Edges::all(padding),
        ..layout
    }
}
