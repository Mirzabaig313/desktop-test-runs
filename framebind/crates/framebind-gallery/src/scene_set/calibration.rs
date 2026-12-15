//! The calibration scenes: each fills the surface with one class of pixels, drawn on a canvas,
//! so a GPU's time per pixel of that class can be read from it (the batch scene: per draw).

use framebind_core::{
    BuildCx, ElementId, LayoutStyle, PaintRect, Painter, Rgba, ShadowStyle, View, Visual,
};
use framebind_widgets::{Theme, TypeRole, theme};

/// The rounded quad's corner radius, in dp.
pub(crate) const ROUNDED_RADIUS_DP: f32 = 24.0;
/// The shadow's blur, in dp.
const SHADOW_BLUR_DP: f32 = 8.0;
const SHADOW_COLOR: Rgba = Rgba(0, 0, 0, 110);
/// One row of the glyph grid: one character, more times than fit across either surface.
pub(crate) const GLYPH_ROW: &str =
    "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";
/// How far apart the diagonal lines start, in dp.
pub(crate) const LINE_SPACING_DP: f32 = 16.0;
/// How many layers the batch scene stacks, each a 1 px quad and a 1 px line over it.
const LAYERS: usize = 200;

/// A calibration scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Calibration {
    /// One opaque quad with square corners and no border.
    PlainQuad,
    /// One opaque quad with 24 dp corners.
    RoundedQuad,
    /// One shadow.
    Shadow,
    /// A grid of one character.
    Glyphs,
    /// A grid of 1 px diagonal lines.
    Lines,
    /// 200 layers of a 1 px quad under a 1 px line: 400 draws over one pixel.
    Batches,
    /// Nothing but the clear colour.
    Empty,
}

impl Calibration {
    /// Every calibration scene: the tests check that [`SceneId::ALL`](super::SceneId::ALL)
    /// holds each.
    #[cfg(test)]
    pub(crate) const ALL: [Calibration; 7] = [
        Calibration::PlainQuad,
        Calibration::RoundedQuad,
        Calibration::Shadow,
        Calibration::Glyphs,
        Calibration::Lines,
        Calibration::Batches,
        Calibration::Empty,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Calibration::PlainQuad => "Calibration: plain quad",
            Calibration::RoundedQuad => "Calibration: rounded quad",
            Calibration::Shadow => "Calibration: shadow",
            Calibration::Glyphs => "Calibration: glyphs",
            Calibration::Lines => "Calibration: lines",
            Calibration::Batches => "Calibration: batches",
            Calibration::Empty => "Calibration: empty",
        }
    }

    /// Draws the scene's class over the whole canvas.
    fn paint(self, p: &mut Painter<'_>, t: &Theme, scale: f32) {
        let (w, h) = p.size();
        let whole = PaintRect::new(0.0, 0.0, w, h);
        match self {
            Calibration::PlainQuad => p.fill_rect(whole, [0.0; 4], t.colors.primary),
            Calibration::RoundedQuad => {
                p.fill_rect(whole, [ROUNDED_RADIUS_DP; 4], t.colors.primary);
            }
            Calibration::Shadow => {
                p.shadow(
                    whole,
                    0.0,
                    ShadowStyle::new(0.0, SHADOW_BLUR_DP, SHADOW_COLOR),
                );
            }
            Calibration::Glyphs => glyph_grid(p, t, h),
            Calibration::Lines => line_grid(p, t, scale),
            Calibration::Batches => layers(p, t, scale),
            Calibration::Empty => {}
        }
    }
}

/// Rows of [`GLYPH_ROW`] in body type, one under the other, down to the bottom.
fn glyph_grid(p: &mut Painter<'_>, t: &Theme, h: f32) {
    let body = t.type_scale.get(TypeRole::Body);
    let style = body.text_style();
    let mut y = 0.0;
    while y < h {
        p.text(GLYPH_ROW, (0.0, y), &style, t.colors.on_surface);
        y += body.size * body.line_height;
    }
}

/// Parallel 45° lines one physical px wide, [`LINE_SPACING_DP`] apart, across the canvas.
fn line_grid(p: &mut Painter<'_>, t: &Theme, scale: f32) {
    let (w, h) = p.size();
    let mut x = -h;
    while x < w {
        p.line((x, 0.0), (x + h, h), 1.0 / scale, t.colors.on_surface);
        x += LINE_SPACING_DP;
    }
}

/// [`LAYERS`] layers at the top-left pixel: a 1 px quad, then a 1 px line over it. A line makes
/// an instance whatever the font, where a 1 px glyph can rasterise to nothing, so the two kinds
/// alternate and each layer starts a new batch.
fn layers(p: &mut Painter<'_>, t: &Theme, scale: f32) {
    let px = 1.0 / scale;
    for _ in 0..LAYERS {
        p.fill_rect(PaintRect::new(0.0, 0.0, px, px), [0.0; 4], t.colors.primary);
        p.line((0.0, 0.0), (px, 0.0), px, t.colors.on_surface);
    }
}

/// The calibration scene `k`: a canvas over the whole surface, its root in the theme
/// background (the clear colour, so the root draws nothing).
pub(super) fn surface(k: Calibration) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let env = cx.env();
        let (dark, scale) = (env.dark, env.scale);
        let root = cx.element();
        let grow = LayoutStyle {
            grow: 1.0,
            ..LayoutStyle::default()
        };
        let canvas = cx.canvas(grow, move |p| {
            k.paint(p, &theme(dark.get()), scale.get());
        });
        cx.set_children(root, &[canvas]);
        cx.bind_layout(root, move || grow);
        cx.bind_visual(root, move || {
            Visual::default().background(theme(dark.get()).colors.background)
        });
        root
    }
}
