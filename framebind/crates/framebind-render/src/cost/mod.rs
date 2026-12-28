//! What a scene costs the GPU, as the area each class of shader shades.
//!
//! It is a model, not a measurement. Areas are those of the clipped shapes, not counts of
//! fragments. Helper fragments at edges and the GPU's own culling are left out.
//!
//! [`Scene::cost`](crate::scene::Scene::cost) prices the scene with every renderer stage off, and
//! [`Scene::cost_for`](crate::scene::Scene::cost_for) as it is drawn under a config.

use std::mem::size_of;

use crate::clip::{PixelRect, snap_clip};
use crate::draw_plan::{GlassForm, picture_runs};
use crate::geometry::{Rect, Size};
use crate::instances::{
    ColorGlyphInstance, GlassInstance, GlyphInstance, LineInstance, PictureInstance, QuadInstance,
    ShadowInstance, glass_fallback_quad,
};
use crate::lines::{LineRoute, extra_line_draws};
use crate::pack::opaque::{FrameOrdering, RunCount, Split, frame_ordering};
use crate::renderer_config::{OpaquePathPlan, RendererConfig};
use crate::scene::{
    Bounds, Clipped, Kind, LINE_FEATHER_PAD, Line, Quad, Scene, line_half_width, shadow_extent,
};

pub use self::glass::GlassCost;
use self::opaque::{Region, RunTally};

/// The instances of one class and the area they shade.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ClassCost {
    /// How many instances shade pixels in this class.
    pub instances: usize,
    /// The sum of their areas, in square physical pixels.
    pub area_px: f64,
}

impl ClassCost {
    /// A class of `instances` instances that shade `area_px`.
    pub const fn new(instances: usize, area_px: f64) -> Self {
        Self { instances, area_px }
    }

    fn add(&mut self, area_px: f64) {
        self.instances += 1;
        self.area_px += area_px;
    }
}

/// What one frame costs. Made by [`Scene::cost`] and [`Scene::cost_for`]. The [module](crate::cost)
/// says what the areas mean.
///
/// Every instance is in exactly one of the shaded classes, from [`opaque_flat`](Self::opaque_flat)
/// to [`picture`](Self::picture).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FrameCost {
    /// Interiors of opaque quads, drawn without blending. Zero without the opaque path.
    pub opaque_flat: ClassCost,
    /// Quads without a radius or a visible border.
    pub blended_plain: ClassCost,
    /// Quads with a radius or a visible border.
    pub rounded: ClassCost,
    /// Shadows, over their blurred extent.
    pub shadow: ClassCost,
    /// Grey glyphs, over their whole rectangles.
    pub glyph: ClassCost,
    /// Colour glyphs, over their whole rectangles.
    pub color_glyph: ClassCost,
    /// Lines, over their rotated rectangle.
    pub line: ClassCost,
    /// Pictures, over their rectangles.
    pub picture: ClassCost,
    /// Area that is rasterised but discarded, because it lies outside the instance's clip.
    pub outside_clip: ClassCost,
    /// Area that the depth test rejects before it is shaded, because the interior of a later quad
    /// covers it.
    ///
    /// It is not in any other class and not in [`FrameCost::overdraw`]. It counts once for each
    /// primitive under the interior. The instances are counted in their own class too. Zero unless
    /// the opaque path orders the frame by depth.
    pub hidden: ClassCost,
    /// The surface's area, in square physical pixels.
    pub surface_px: f64,
    /// Every instance drawn. A split quad counts as its interior and its strips.
    pub instances: usize,
    /// The bytes of instance data the frame uploads.
    pub instance_bytes: u64,
    /// The scene's batches.
    pub batches: usize,
    /// Draw calls. A picture batch needs one per run of one slot, and a line batch one per run of
    /// lines that do or do not need a clip test. The opaque path draws quads by run and not by
    /// batch.
    pub draws: usize,
    /// How often the clip changes from one instance to the next, counted within each batch.
    pub clip_runs: usize,
    /// What the glass pass costs. [`Scene::cost`] and [`Scene::cost_for`] give what it would cost,
    /// and also count each surface as the fallback quad in the classes above. In the report of a
    /// backend that runs the pass, a surface drawn as glass is only here and in
    /// [`FrameCost::instances`].
    pub glass: GlassCost,
}

impl FrameCost {
    /// A cost with every count and area 0.
    pub const fn new() -> Self {
        Self {
            opaque_flat: ClassCost::new(0, 0.0),
            blended_plain: ClassCost::new(0, 0.0),
            rounded: ClassCost::new(0, 0.0),
            shadow: ClassCost::new(0, 0.0),
            glyph: ClassCost::new(0, 0.0),
            color_glyph: ClassCost::new(0, 0.0),
            line: ClassCost::new(0, 0.0),
            picture: ClassCost::new(0, 0.0),
            outside_clip: ClassCost::new(0, 0.0),
            hidden: ClassCost::new(0, 0.0),
            surface_px: 0.0,
            instances: 0,
            instance_bytes: 0,
            batches: 0,
            draws: 0,
            clip_runs: 0,
            glass: GlassCost::new(),
        }
    }

    /// The shaded area over the surface's area: 2.0 means that each pixel is shaded twice on
    /// average. 0.0 for a surface without area.
    pub fn overdraw(&self) -> f64 {
        if self.surface_px <= 0.0 {
            return 0.0;
        }
        let shaded: f64 = [
            self.opaque_flat,
            self.blended_plain,
            self.rounded,
            self.shadow,
            self.glyph,
            self.color_glyph,
            self.line,
            self.picture,
        ]
        .iter()
        .map(|class| class.area_px)
        .sum();
        shaded / self.surface_px
    }
}

#[cfg(test)]
thread_local! {
    /// Counts the costs computed on this thread.
    pub(crate) static COST_CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl Scene {
    /// The cost on a surface of this size with every renderer stage off. Does not allocate, so a
    /// host can call it for every frame.
    pub fn cost(&self, surface: Size) -> FrameCost {
        self.cost_routed(surface, ClipRouting::FragmentTest, GlassForm::Fallback)
    }

    /// The cost on a surface of this size, drawn under `config`.
    ///
    /// [`RendererStage::ClampedClip`](crate::renderer_config::RendererStage::ClampedClip) cuts
    /// shapes to the clip before they are rasterised, so [`FrameCost::outside_clip`] only holds
    /// lines that cross their clip.
    /// [`RendererStage::OpaquePath`](crate::renderer_config::RendererStage::OpaquePath) moves the
    /// interiors of opaque quads to [`FrameCost::opaque_flat`] and what they cover to
    /// [`FrameCost::hidden`].
    ///
    /// With the opaque path on, every primitive is compared with the quads after it. That is too
    /// slow for every frame of a host. It prices a device that supports every stage and an instance
    /// ring that holds the whole frame.
    pub fn cost_for(&self, surface: Size, config: &RendererConfig) -> FrameCost {
        let routing = ClipRouting::of(config, u32::MAX);
        let fallback = GlassForm::Fallback;
        self.cost_walk(surface, routing, fallback, opaque_ordering(self, config))
    }

    /// The cost of the frame drawn in runs, with the clamped pipelines. Nothing is hidden, so every
    /// class has its whole area.
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) fn cost_in_runs(&self, surface: Size) -> FrameCost {
        let routing = ClipRouting::Clamped {
            kept_lines: u32::MAX,
        };
        let runs = Some(FrameOrdering::Runs);
        self.cost_walk(surface, routing, GlassForm::Fallback, runs)
    }

    /// The cost as a backend draws the scene, with its clip routing and its glass. Without the
    /// opaque path.
    pub(crate) fn cost_routed(
        &self,
        surface: Size,
        routing: ClipRouting,
        glass: GlassForm<'_>,
    ) -> FrameCost {
        self.cost_walk(surface, routing, glass, None)
    }

    /// The cost as a backend draws the scene, with the opaque path when `opaque` says how it
    /// ordered the frame. That compares every primitive with the quads after it, so call it only
    /// for a report.
    #[cfg_attr(
        not(target_os = "windows"),
        expect(
            dead_code,
            reason = "the Direct3D 11 backend, its only caller, is built on Windows only"
        )
    )]
    pub(crate) fn cost_drawn(
        &self,
        surface: Size,
        (routing, glass): (ClipRouting, GlassForm<'_>),
        opaque: Option<FrameOrdering>,
    ) -> FrameCost {
        self.cost_walk(surface, routing, glass, opaque)
    }

    /// `opaque` is how the opaque path orders the frame, or `None` without it.
    fn cost_walk(
        &self,
        surface: Size,
        routing: ClipRouting,
        glass: GlassForm<'_>,
        opaque: Option<FrameOrdering>,
    ) -> FrameCost {
        #[cfg(test)]
        COST_CALLS.with(|calls| calls.set(calls.get() + 1));
        let view = View {
            screen: Bounds {
                x0: 0.0,
                y0: 0.0,
                x1: surface.w as f32,
                y1: surface.h as f32,
            },
            surface,
            clamped: matches!(routing, ClipRouting::Clamped { .. }),
            scene: self,
            glass,
            opaque,
            later_quads: 0,
        };
        let mut cost = FrameCost {
            surface_px: f64::from(surface.w) * f64::from(surface.h),
            ..FrameCost::default()
        };
        // The end of the last quad batch. Quads from here on draw after any other primitive.
        let mut quads_before = 0;
        let mut tally = opaque.map(RunTally::new);
        self.for_each_batch(|batch| {
            cost.batches += 1;
            let mut run = None;
            let quad_batch = batch.kind == Kind::Quad;
            // The quads of the opaque path are drawn by run, counted at the end.
            if batch.kind == Kind::Glass {
                cost.draws += glass.runs(batch.range.clone(), u32::MAX).count();
            } else if !(quad_batch && tally.is_some()) {
                cost.draws += 1;
            }
            // One draw per run of one slot.
            if batch.kind == Kind::Picture {
                let runs = picture_runs(&self.pictures, batch.range.clone()).count();
                cost.draws += runs.saturating_sub(1);
            }
            let end = batch.range.end as usize;
            for i in batch.range {
                if let (false, Some(tally)) = (quad_batch, tally.as_mut()) {
                    tally.other_kind();
                }
                let later_quads = if quad_batch {
                    i as usize + 1
                } else {
                    quads_before
                };
                let at = View {
                    later_quads,
                    ..view
                };
                let clip = cost.add_instance(batch.kind, i as usize, at, tally.as_mut());
                let on_screen = Bounds::of(clip).intersect(view.screen);
                let edges = [on_screen.x0, on_screen.y0, on_screen.x1, on_screen.y1];
                if run != Some(edges) {
                    cost.clip_runs += 1;
                    run = Some(edges);
                }
            }
            if quad_batch {
                quads_before = end;
            }
        });
        if let ClipRouting::Clamped { kept_lines } = routing {
            cost.draws += extra_line_draws(self, surface, kept_lines);
        }
        if let (Some(ordering), Some(tally)) = (opaque, tally) {
            cost.add_run_draws(ordering, tally.finish());
        }
        cost.glass.reused = glass.reused_surfaces();
        cost
    }
}

impl FrameCost {
    /// Counts the draws of the opaque path's quads. With depth all interiors are one draw.
    fn add_run_draws(&mut self, ordering: FrameOrdering, runs: RunCount) {
        self.draws += runs.with_pieces;
        match ordering {
            FrameOrdering::Runs => self.draws += runs.with_interiors,
            FrameOrdering::Depth => self.draws += usize::from(self.opaque_flat.instances > 0),
        }
    }
}

/// How the opaque path orders `scene` under `config`, or `None` when it is off.
fn opaque_ordering(scene: &Scene, config: &RendererConfig) -> Option<FrameOrdering> {
    if config.opaque_path_plan() != OpaquePathPlan::On {
        return None;
    }
    #[cfg(any(test, feature = "lab"))]
    if config.allows_lab_override() && config.depth_choice() == Some(false) {
        return Some(FrameOrdering::Runs);
    }
    Some(frame_ordering(scene))
}

/// Where the clip is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipRouting {
    /// In the fragment shaders.
    FragmentTest,
    /// By the clamped pipelines. The ring keeps the first `kept_lines` lines, and only they are
    /// drawn.
    Clamped { kept_lines: u32 },
}

impl ClipRouting {
    /// The routing `config` asks for. A device without the clamped pipelines draws otherwise.
    pub(crate) fn of(config: &RendererConfig, kept_lines: u32) -> Self {
        if config.clamps_clip() {
            Self::Clamped { kept_lines }
        } else {
            Self::FragmentTest
        }
    }
}

/// What the walk knows besides the instance.
#[derive(Clone, Copy)]
struct View<'s> {
    /// The surface as [`Bounds`].
    screen: Bounds,
    surface: Size,
    /// Whether the clamped pipelines draw.
    clamped: bool,
    scene: &'s Scene,
    glass: GlassForm<'s>,
    /// How the opaque path orders the frame. `None` without it.
    opaque: Option<FrameOrdering>,
    /// The quads from this index on draw after the current instance.
    later_quads: usize,
}

/// The class an instance is shaded in.
#[derive(Clone, Copy)]
enum Class {
    OpaqueFlat,
    BlendedPlain,
    Rounded,
    Shadow,
    Glyph,
    ColorGlyph,
    Line,
    Picture,
}

impl FrameCost {
    /// Adds instance `i` of `kind` and returns its clip.
    fn add_instance(
        &mut self,
        kind: Kind,
        i: usize,
        view: View,
        tally: Option<&mut RunTally>,
    ) -> Rect {
        let scene = view.scene;
        match kind {
            Kind::Shadow => {
                let s = &scene.shadows[i];
                let extent = shadow_extent(&s.item);
                self.add_rect::<ShadowInstance>(Class::Shadow, extent, s.clip, view);
                s.clip
            }
            Kind::Quad => {
                let q = &scene.quads[i];
                let cut = tally.map(|tally| tally.quad(q, view.surface));
                self.add_quad(q, view, cut);
                q.clip
            }
            Kind::Picture => {
                let p = &scene.pictures[i];
                self.add_rect::<PictureInstance>(Class::Picture, p.item.bounds, p.clip, view);
                p.clip
            }
            // A frame without the glass pass reports what the pass would cost. A frame with it
            // reports nothing for a surface that turned to its fallback.
            Kind::Glass => {
                let c = &scene.glass[i];
                let placed = view.glass.placed(i).is_some();
                if placed {
                    self.instances += 1;
                    self.instance_bytes += size_of::<GlassInstance>() as u64;
                } else {
                    self.add_quad(&glass_fallback_quad(c), view, None);
                }
                if placed || matches!(view.glass, GlassForm::Fallback) {
                    self.add_glass(i, view);
                }
                c.clip
            }
            Kind::Line => {
                let l = &scene.lines[i];
                self.add_line(&l.item, l.clip, view);
                l.clip
            }
            Kind::Glyph => {
                let g = &scene.glyphs[i];
                self.add_rect::<GlyphInstance>(Class::Glyph, g.item.bounds, g.clip, view);
                g.clip
            }
            Kind::ColorGlyph => {
                let g = &scene.color_glyphs[i];
                let bounds = g.item.bounds;
                self.add_rect::<ColorGlyphInstance>(Class::ColorGlyph, bounds, g.clip, view);
                g.clip
            }
        }
    }

    /// Adds an instance of type `T` that covers `extent`.
    fn add_rect<T>(&mut self, class: Class, extent: Rect, clip: Rect, view: View) {
        self.record::<T>(class, rect_areas(extent, clip, view));
        self.hide(class, view, || {
            Region::Rect(kept_bounds(extent, clip, view))
        });
    }

    /// `cut` is how the packer cuts the quad, with the opaque path on.
    fn add_quad(&mut self, q: &Clipped<Quad>, view: View, cut: Option<Split>) {
        let class = if is_rounded(&q.item) {
            Class::Rounded
        } else {
            Class::BlendedPlain
        };
        if let Some(cut) = cut
            && self.add_cut_quad(q, class, (cut, view))
        {
            return;
        }
        self.add_rect::<QuadInstance>(class, q.item.bounds, q.clip, view);
    }

    fn add_line(&mut self, l: &Line, clip: Rect, view: View) {
        let quad = line_quad(l);
        let raster = polygon_area_in(&quad, view.screen);
        // A line inside its clip is drawn without a clip test, so its whole quad is shaded.
        let tested =
            !view.clamped || LineRoute::of(l, clip, view.surface) == LineRoute::WithClipTest;
        let shaded = if tested {
            Bounds::of(clip).intersect(view.screen)
        } else {
            view.screen
        };
        let clipped = polygon_area_in(&quad, shaded);
        self.record::<LineInstance>(Class::Line, (clipped, raster));
        self.hide(Class::Line, view, || Region::Line {
            quad,
            within: shaded,
        });
    }

    /// Counts an instance of type `T` with its `(clipped, raster)` areas.
    fn record<T>(&mut self, class: Class, (clipped, raster): (f64, f64)) {
        self.instances += 1;
        self.instance_bytes += size_of::<T>() as u64;
        self.class_mut(class).add(clipped);
        let outside = raster - clipped;
        if outside > 0.0 {
            self.outside_clip.add(outside);
        }
    }

    fn class_mut(&mut self, class: Class) -> &mut ClassCost {
        match class {
            Class::OpaqueFlat => &mut self.opaque_flat,
            Class::BlendedPlain => &mut self.blended_plain,
            Class::Rounded => &mut self.rounded,
            Class::Shadow => &mut self.shadow,
            Class::Glyph => &mut self.glyph,
            Class::ColorGlyph => &mut self.color_glyph,
            Class::Line => &mut self.line,
            Class::Picture => &mut self.picture,
        }
    }
}

/// Whether a quad has a radius or a visible border.
fn is_rounded(q: &Quad) -> bool {
    let border_shows = q.border_width != 0.0 && q.border.3 != 0;
    border_shows || q.radii.iter().any(|r| *r != 0.0)
}

/// The `(clipped, raster)` areas of a rectangle. The clamped pipelines rasterise only what is
/// inside the clip, so there both are the same.
fn rect_areas(extent: Rect, clip: Rect, view: View) -> (f64, f64) {
    if view.clamped {
        let kept = area(kept_bounds(extent, clip, view));
        return (kept, kept);
    }
    let covered = Bounds::covered(extent);
    // Before intersecting: `f32::max` and `min` would replace a NaN edge.
    if covered.is_empty() {
        return (0.0, 0.0);
    }
    let raster = covered.intersect(view.screen);
    let clipped = raster.intersect(Bounds::of(clip));
    (area(clipped), area(raster))
}

/// What a clamped pipeline rasterises of `extent`. Empty when an edge is NaN.
fn kept_bounds(extent: Rect, clip: Rect, view: View) -> Bounds {
    let covered = Bounds::covered(extent);
    // As in [`rect_areas`].
    if covered.is_empty() {
        return Bounds::default();
    }
    covered
        .intersect(view.screen)
        .intersect(snapped_bounds(clip, view.surface))
}

/// The pixels `clip` keeps.
fn snapped_bounds(clip: Rect, surface: Size) -> Bounds {
    pixel_bounds(snap_clip(clip.to_array(), surface))
}

fn pixel_bounds(rect: PixelRect) -> Bounds {
    Bounds {
        x0: rect.x as f32,
        y0: rect.y as f32,
        x1: (rect.x + rect.w) as f32,
        y1: (rect.y + rect.h) as f32,
    }
}

fn area(b: Bounds) -> f64 {
    if b.is_empty() {
        return 0.0;
    }
    // In `f64`, since the difference of two large `f32` edges would round.
    (f64::from(b.x1) - f64::from(b.x0)) * (f64::from(b.y1) - f64::from(b.y0))
}

/// A convex polygon. A quadrilateral cut by the four edges of a box has at most 8 vertices.
#[derive(Clone, Copy)]
pub(crate) struct Polygon {
    points: [[f64; 2]; 8],
    len: usize,
}

impl Polygon {
    fn push(&mut self, p: [f64; 2]) {
        self.points[self.len] = p;
        self.len += 1;
    }

    pub(crate) fn points(&self) -> &[[f64; 2]] {
        &self.points[..self.len]
    }
}

/// The quad `line.wgsl` draws for `l`: the segment's rectangle grown by the half-width and the
/// feather, turned along the segment. A dot has the direction (1, 0), as in the shader.
pub(crate) fn line_quad(l: &Line) -> Polygon {
    let [ax, ay] = l.from.map(f64::from);
    let (dx, dy) = (f64::from(l.to[0]) - ax, f64::from(l.to[1]) - ay);
    let len = dx.hypot(dy);
    let dir = if len > 0.0 {
        [dx / len, dy / len]
    } else {
        [1.0, 0.0]
    };
    let normal = [-dir[1], dir[0]];
    let pad = f64::from(line_half_width(l.width) + LINE_FEATHER_PAD);
    let mut quad = Polygon {
        points: [[0.0; 2]; 8],
        len: 0,
    };
    for (along, across) in [
        (-pad, -pad),
        (len + pad, -pad),
        (len + pad, pad),
        (-pad, pad),
    ] {
        quad.push([
            ax + dir[0] * along + normal[0] * across,
            ay + dir[1] * along + normal[1] * across,
        ]);
    }
    quad
}

/// The area of a convex polygon inside `b`.
fn polygon_area_in(polygon: &Polygon, b: Bounds) -> f64 {
    if b.is_empty() {
        return 0.0;
    }
    let edges = [
        (0, f64::from(b.x0), true),
        (0, f64::from(b.x1), false),
        (1, f64::from(b.y0), true),
        (1, f64::from(b.y1), false),
    ];
    let mut cut = *polygon;
    for (axis, at, keep_above) in edges {
        cut = clip_to_half_plane(&cut, axis, at, keep_above);
    }
    shoelace(cut.points())
}

/// Sutherland-Hodgman against one edge. Keeps what is at or above `at` on `axis`, or at or below
/// it.
fn clip_to_half_plane(polygon: &Polygon, axis: usize, at: f64, keep_above: bool) -> Polygon {
    let inside = |p: [f64; 2]| {
        if keep_above {
            p[axis] >= at
        } else {
            p[axis] <= at
        }
    };
    let mut out = Polygon {
        points: [[0.0; 2]; 8],
        len: 0,
    };
    let points = polygon.points();
    for (i, &a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        if inside(a) {
            out.push(a);
        }
        if inside(a) != inside(b) {
            let t = (at - a[axis]) / (b[axis] - a[axis]);
            out.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
        }
    }
    out
}

/// The area of a simple polygon.
fn shoelace(points: &[[f64; 2]]) -> f64 {
    let twice: f64 = (0..points.len())
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    twice.abs() / 2.0
}

mod glass;
mod opaque;

#[cfg(test)]
mod tests;
