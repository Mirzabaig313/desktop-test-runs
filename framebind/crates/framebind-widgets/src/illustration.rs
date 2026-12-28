//! The illustration widget: icon outlines drawn on top of one another, each in its own theme
//! colour.
//!
//! A layer is rasterised as a mask of at most [`MAX_ILLUSTRATION_MASK_PX`] a side. When the
//! illustration is larger on the screen, holder elements around the layers scale that mask up.

use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, IconData, LayoutStyle, MAX_DP, MAX_TRANSFORM_SCALE, Offsets,
    Position, Signal, Transform, View, warn,
};

use crate::TextValue;
use crate::containers::{fill_parent, hidden, name_image};
use crate::icon::square;
use crate::look::theme_source;
use crate::theme::ColorRole;

/// The most layers an [`Illustration`] draws. It leaves out any past this number and warns once
/// with `IllustrationLayersCut`.
pub const MAX_ILLUSTRATION_LAYERS: usize = 8;

/// The side of an [`Illustration`] when no [`size`](Illustration::size) is given, in dp.
pub const DEFAULT_ILLUSTRATION_DP: f32 = 128.0;

/// The largest mask of a layer, in physical pixels a side. A layer that is larger on the screen is
/// scaled up from it and looks softer.
///
/// It is the text painter's own limit for an icon at its default atlas size, a quarter of the
/// atlas's side. With a smaller atlas (`TextPainter::with_atlas`) the painter can refuse a mask of
/// this size: the layer then draws nothing and the painter warns with `IconTooBig`.
pub const MAX_ILLUSTRATION_MASK_PX: f32 = 512.0;

/// The upper bound of [`Env::scale`](framebind_core::Env::scale), in physical pixels per dp.
/// Holders are counted for it, so a density change builds no element.
const MAX_DENSITY: f32 = 16.0;

/// An illustration: see [`illustration`].
#[must_use]
pub struct Illustration {
    /// In paint order.
    layers: Vec<(IconData, ColorRole)>,
    /// How many layers were left out.
    cut: u64,
    size: f32,
    label: Option<Rc<dyn Fn() -> String>>,
}

/// A picture of several colours, such as the drawing over an empty list. It starts with no layers,
/// [`DEFAULT_ILLUSTRATION_DP`] square.
///
/// Its layers are single-colour outlines ([`IconData`]) that all fill the square, so they need the
/// same view box. It does not grow with the user's font scale.
///
/// Screen readers skip it unless it has a [`label`](Illustration::label), which makes it one image
/// with that name.
pub fn illustration() -> Illustration {
    Illustration {
        layers: Vec::new(),
        cut: 0,
        size: DEFAULT_ILLUSTRATION_DP,
        label: None,
    }
}

impl Illustration {
    /// Adds the outline `icon` in the colour `color` on top of the earlier layers. Past
    /// [`MAX_ILLUSTRATION_LAYERS`] it adds nothing.
    pub fn layer(mut self, icon: IconData, color: ColorRole) -> Self {
        if self.layers.len() < MAX_ILLUSTRATION_LAYERS {
            self.layers.push((icon, color));
        } else {
            self.cut = self.cut.saturating_add(1);
        }
        self
    }

    /// The side of the square in dp, [`DEFAULT_ILLUSTRATION_DP`] by default. A size that is not
    /// finite and positive draws nothing.
    pub fn size(mut self, dp: f32) -> Self {
        self.size = dp;
        self
    }

    /// The name for screen readers, which skip the illustration otherwise. Leave it out when a text
    /// beside it says the same.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }
}

/// 0 draws nothing.
fn laid_out_side(dp: f32) -> f32 {
    if dp.is_finite() && dp > 0.0 {
        dp.min(MAX_DP)
    } else {
        0.0
    }
}

/// How much a layer's mask is scaled up to cover `side` dp at `scale` pixels per dp.
fn zoom(side: f32, scale: f32) -> f32 {
    (side * scale / MAX_ILLUSTRATION_MASK_PX).max(1.0)
}

/// The part of `zoom` that the holder at `level` paints, 0 being the outermost. One transform
/// scales by at most [`MAX_TRANSFORM_SCALE`].
fn zoom_share(zoom: f32, level: u8) -> f32 {
    (zoom / MAX_TRANSFORM_SCALE.powi(i32::from(level))).clamp(1.0, MAX_TRANSFORM_SCALE)
}

/// How many nested holders `side` dp needs on the densest screen: 1 to 6.
fn holder_count(side: f32) -> u8 {
    let needed = zoom(side, MAX_DENSITY);
    let mut count = 1;
    let mut reach = MAX_TRANSFORM_SCALE;
    while reach < needed {
        count += 1;
        reach *= MAX_TRANSFORM_SCALE;
    }
    count
}

fn layer_box(side: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(0.0),
            start: Some(0.0),
            ..Offsets::default()
        },
        width: Dimension::Dp(side),
        height: Dimension::Dp(side),
        shrink: 0.0,
        ..LayoutStyle::default()
    }
}

/// Builds the nested holders in `root` and returns the innermost one. Hiding the outermost hides
/// all layers from screen readers.
fn holders(cx: &mut BuildCx, root: ElementId, side: f32, scale: Signal<f32>) -> ElementId {
    let mut parent = root;
    for level in 0..holder_count(side) {
        let holder = cx.element();
        cx.bind_layout(holder, fill_parent);
        cx.bind_transform(holder, move || {
            Transform::scale_about(zoom_share(zoom(side, scale.get()), level), (0.0, 0.0))
        });
        if level == 0 {
            cx.bind_semantics(holder, hidden);
        }
        cx.set_children(parent, &[holder]);
        parent = holder;
    }
    parent
}

impl View for Illustration {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Illustration {
            layers,
            cut,
            size,
            label,
        } = self;
        if cut > 0 {
            warn("IllustrationLayersCut", cut);
        }
        let side = laid_out_side(size);
        let source = theme_source(cx);
        let scale = cx.env().scale;
        let root = cx.element();
        cx.bind_layout(root, move || square(side));
        let inner = holders(cx, root, side, scale);
        let children: Vec<ElementId> = layers
            .into_iter()
            .map(|(icon, role)| {
                let e = cx.icon(icon, side, move || source.get().colors.get(role));
                // The holders scale this back to `side`.
                cx.bind_layout(e, move || layer_box(side / zoom(side, scale.get())));
                e
            })
            .collect();
        cx.set_children(inner, &children);
        name_image(cx, root, label);
        root
    }
}
