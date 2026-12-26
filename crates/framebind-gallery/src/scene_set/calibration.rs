//! The calibration scenes: each fills the surface with one class of pixels, drawn on a canvas,
//! so a GPU's time per pixel of that class can be read from it (the batch scene: per draw).

use framebind_core::{
    BuildCx, ElementId, LayoutStyle, PaintRect, Painter, Rgba, ShadowStyle, View, Visual,
};
use framebind_widgets::{Theme, TypeRole, default_theme};

use super::glass;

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
/// The side of the checker's squares under the glass surface, in dp, and how many columns and rows it
/// has.
const CHECK_DP: f32 = 10.0;
const CHECKER: (usize, usize) = (34, 26);
/// The height of the stripes under the glass capsule, in dp, and how many there are.
const STRIPES_DP: f32 = 140.0;
const LENS_STRIPES: usize = 200;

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
    /// One glass surface, 200 by 120 dp, over a checker.
    Glass,
    /// One glass capsule, 44 dp tall, over 1 px stripes and text: its bent and lit rim.
    GlassLens,
}

impl Calibration {
    /// Every calibration scene: the tests check that [`SceneId::ALL`](super::SceneId::ALL)
    /// holds each.
    #[cfg(test)]
    pub(crate) const ALL: [Calibration; 9] = [
        Calibration::PlainQuad,
        Calibration::RoundedQuad,
        Calibration::Shadow,
        Calibration::Glyphs,
        Calibration::Lines,
        Calibration::Batches,
        Calibration::Empty,
        Calibration::Glass,
        Calibration::GlassLens,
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
            Calibration::Glass => "Calibration: glass",
            Calibration::GlassLens => "Calibration: glass lens",
        }
    }

    /// Draws the scene's class over the whole canvas, or what lies under its glass surface.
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
            Calibration::Glass => checker(p, t, scale),
            Calibration::GlassLens => stripes_and_text(p, t, scale),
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

/// A checker of squares of [`CHECK_DP`], to whole physical px, in the middle of the canvas and past
/// the reach of the glass over it on every side: one rectangle of the first colour, and the squares of
/// the second over it.
fn checker(p: &mut Painter<'_>, t: &Theme, scale: f32) {
    let (w, h) = p.size();
    let (columns, rows) = CHECKER;
    let whole = |dp: f32| (dp * scale).round() / scale;
    let side = whole(CHECK_DP);
    let left = whole((w - side * columns as f32) / 2.0);
    let top = whole((h - side * rows as f32) / 2.0);
    let ground = PaintRect::new(left, top, side * columns as f32, side * rows as f32);
    p.fill_rect(ground, [0.0; 4], t.colors.primary);
    let places = (0..rows).flat_map(|row| (0..columns).map(move |column| (column, row)));
    for (column, row) in places.filter(|(column, row)| (column + row) % 2 == 1) {
        let (x, y) = (left + side * column as f32, top + side * row as f32);
        p.fill_rect(PaintRect::new(x, y, side, side), [0.0; 4], t.colors.surface);
    }
}

/// Upright stripes one physical px wide, a px apart, left of the middle, and two lines of text right
/// of it, under the capsule's place.
fn stripes_and_text(p: &mut Painter<'_>, t: &Theme, scale: f32) {
    let (w, h) = p.size();
    let (middle, top) = (
        (w / 2.0 * scale).round() / scale,
        h / 2.0 - STRIPES_DP / 2.0,
    );
    for i in 0..LENS_STRIPES {
        let x = middle - (2.0 * (LENS_STRIPES - i) as f32 - 0.5) / scale;
        let ends = ((x, top), (x, top + STRIPES_DP));
        p.line(ends.0, ends.1, 1.0 / scale, t.colors.on_surface);
    }
    let body = t.type_scale.get(TypeRole::Body);
    let style = body.text_style();
    for (i, line) in ["Glass bends this", "line at its rim."].iter().enumerate() {
        let y = h / 2.0 + (i as f32 - 1.0) * body.size * body.line_height;
        p.text(line, (middle + 4.0, y), &style, t.colors.on_surface);
    }
}

/// The calibration scene `k`: a canvas over the whole surface, its root in the theme
/// background (the clear colour, so the root draws nothing), and a glass surface over it in the two
/// glass scenes.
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
            k.paint(p, &default_theme(dark.get()), scale.get());
        });
        let pane = match k {
            Calibration::Glass => Some(glass::rectangle().build(cx)),
            Calibration::GlassLens => Some(glass::small_capsule().build(cx)),
            _ => None,
        };
        let children: Vec<ElementId> = [Some(canvas), pane].into_iter().flatten().collect();
        cx.set_children(root, &children);
        cx.bind_layout(root, move || grow);
        cx.bind_visual(root, move || {
            Visual::default().background(default_theme(dark.get()).colors.background)
        });
        root
    }
}
