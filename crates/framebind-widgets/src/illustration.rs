//! The illustration widget: a picture of several colours made of icon outlines drawn on top of
//! one another, each tinted with its own theme colour.
//!
//! Each layer is a [`BuildCx::icon`] element, so an illustration changes nothing in the core,
//! the text engine or the renderer: its pixels are icon pixels in the grey glyph atlas, kept per
//! outline and pixel size and wiped when evicted, as every icon's are (rule 8).
//!
//! An illustration has no size cap and never draws nothing where a plain icon of its size would
//! be refused. Each layer is rasterised as a mask of at most [`MAX_ILLUSTRATION_MASK_PX`] a
//! side; when the illustration is larger on the screen, the layers sit in holder elements whose
//! paint transform zooms that mask up to the full size ([`BuildCx::bind_transform`]).

use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, IconData, LayoutStyle, MAX_DP, MAX_TRANSFORM_SCALE, Offsets,
    Position, Role, Semantics, Signal, Transform, View, warn,
};

use crate::TextValue;
use crate::containers::{fill_parent, hidden};
use crate::icon::square;
use crate::look::theme_source;
use crate::theme::ColorRole;

/// The most layers an [`Illustration`] draws. [`Illustration::layer`] past it adds nothing, and
/// the build raises one `IllustrationLayersCut` warning whose count is the number left out.
pub const MAX_ILLUSTRATION_LAYERS: usize = 8;

/// The side of an [`Illustration`] when no [`size`](Illustration::size) is given, in dp.
pub const DEFAULT_ILLUSTRATION_DP: f32 = 128.0;

/// The largest mask a layer is rasterised as, in physical pixels a side. A layer that is larger
/// on the screen is drawn from a mask of this side, zoomed by its holders' paint transform, so
/// it looks softer than one drawn at its own size (an edge's ramp widens by the zoom); a layer
/// at or under it is drawn at scale 1, as a plain icon is.
///
/// It is the text painter's own limit: the painter refuses an icon mask over a quarter of its
/// atlas's largest side, 512 px at the 2,048 px atlas of `TextPainter::new` (`draw_icon_scaled`
/// in `framebind-text/src/layout/mod.rs`, a private rule of that crate; the widgets' dense-screen
/// test fails if it drops under this value). A host that gives the painter a smaller atlas
/// (`TextPainter::with_atlas`) can refuse a mask this size: such a layer draws nothing, and the
/// painter raises one `IconTooBig` warning per outline, the first time only.
///
/// At 128 dp a layer is drawn unscaled up to a density of 4. In the worst case, 8 layers of 8
/// different outlines at this mask take 8 × 262,144 = 2,097,152 texels, 50% of the atlas's
/// 4,194,304 at 2,048 px, whatever the illustration's size; two such illustrations on one screen
/// fill it, and a layer that finds no room is tried again a few frames later.
pub const MAX_ILLUSTRATION_MASK_PX: f32 = 512.0;

/// The densest screen the holders are counted for, in physical px per dp: `App::set_viewport`
/// holds [`Env::scale`](framebind_core::Env::scale) to 0.25..=16. Counting for the densest one
/// lets a density change re-run bindings and build no element.
const MAX_DENSITY: f32 = 16.0;

/// An illustration: see [`illustration`].
#[must_use]
pub struct Illustration {
    /// The layers in paint order, at most [`MAX_ILLUSTRATION_LAYERS`].
    layers: Vec<(IconData, ColorRole)>,
    /// How many layers [`Illustration::layer`] left out.
    cut: u64,
    size: f32,
    label: Option<Rc<dyn Fn() -> String>>,
}

/// `illustration`, with no layers, [`DEFAULT_ILLUSTRATION_DP`] square.
///
/// A picture of several colours, such as the drawing over an empty list, made of up to
/// [`MAX_ILLUSTRATION_LAYERS`] single-colour outlines ([`IconData`]) drawn on top of one
/// another in the order they are added, each in its own theme colour. Every layer is drawn as
/// large as the square, so the outlines of one illustration share one view box.
///
/// Without a [`label`](Illustration::label) it is decoration, hidden from accessibility
/// services: an illustration usually sits beside a title that says what it means. With one it
/// is one image named by the label; its layers are never read.
///
/// It keeps its size whatever the user's font scale (it is not text), and a theme switch
/// recolours it without a rebuild. Any size draws on any density: see
/// [`MAX_ILLUSTRATION_MASK_PX`] for how a large one is drawn.
pub fn illustration() -> Illustration {
    Illustration {
        layers: Vec::new(),
        cut: 0,
        size: DEFAULT_ILLUSTRATION_DP,
        label: None,
    }
}

impl Illustration {
    /// Adds a layer on top of the earlier ones: the outline `icon` in the colour `color`.
    /// Past [`MAX_ILLUSTRATION_LAYERS`] layers it adds nothing, and the build raises one
    /// `IllustrationLayersCut` warning whose count is the number left out.
    pub fn layer(mut self, icon: IconData, color: ColorRole) -> Self {
        if self.layers.len() < MAX_ILLUSTRATION_LAYERS {
            self.layers.push((icon, color));
        } else {
            self.cut = self.cut.saturating_add(1);
        }
        self
    }

    /// The side of the square, in dp; [`DEFAULT_ILLUSTRATION_DP`] by default. Any finite
    /// positive size draws whole (one over [`MAX_DP`] is laid out at `MAX_DP`, as every length
    /// is); a size that is not finite or not positive draws nothing, as [`Icon::size`] says.
    ///
    /// [`Icon::size`]: crate::Icon::size
    pub fn size(mut self, dp: f32) -> Self {
        self.size = dp;
        self
    }

    /// Says what the illustration shows: a text or a signal, read again when it changes.
    /// Accessibility services read it as one image with this name. Leave it off when a text
    /// beside it says the same.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }
}

/// The side the illustration is laid out at: `dp` held to [`MAX_DP`], or 0 (nothing drawn) for
/// a size that is not finite or not positive.
fn laid_out_side(dp: f32) -> f32 {
    if dp.is_finite() && dp > 0.0 {
        dp.min(MAX_DP)
    } else {
        0.0
    }
}

/// How many times a layer's mask is zoomed to cover `side` dp at `scale` px per dp: 1 while its
/// side fits [`MAX_ILLUSTRATION_MASK_PX`], else the ratio, so the mask is exactly that side.
fn zoom(side: f32, scale: f32) -> f32 {
    (side * scale / MAX_ILLUSTRATION_MASK_PX).max(1.0)
}

/// The share of `zoom` that holder `level` (0 the outermost) paints: each holder takes up to
/// [`MAX_TRANSFORM_SCALE`], the most one transform paints, and the shares multiply to `zoom`
/// when there are enough holders.
fn zoom_share(zoom: f32, level: u8) -> f32 {
    (zoom / MAX_TRANSFORM_SCALE.powi(i32::from(level))).clamp(1.0, MAX_TRANSFORM_SCALE)
}

/// How many nested holders `side` dp needs on the densest screen: at least 1, so every layer
/// sits under the same structure whatever the density. `side` is at most [`MAX_DP`], so the
/// count is at most 6 (8,388,608 dp × 16 / 512 is 8 to the 6th).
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

/// A layer's box: at the top-left of its holder, `side` dp square.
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

/// Builds the nested holders inside `root` for `side` dp and returns the innermost one. Each
/// covers the root and zooms its children about its top-left corner by its share of the zoom,
/// following the density. The outermost is hidden from accessibility, and its subtree with it:
/// the root's label names the whole picture.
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
                // Laid out at the side the zoom brings back to `side`: the mask fits the bound.
                cx.bind_layout(e, move || layer_box(side / zoom(side, scale.get())));
                e
            })
            .collect();
        cx.set_children(inner, &children);
        match label {
            Some(label) => cx.bind_semantics(root, move || Semantics {
                role: Role::Image,
                label: Some(label()),
                ..Semantics::default()
            }),
            None => cx.bind_semantics(root, hidden),
        }
        root
    }
}
