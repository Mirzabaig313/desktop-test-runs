//! What a scene costs the GPU, as area per shader class: the arithmetic of the gallery's
//! List-frame meter, for every kind and class.
//!
//! The model's limits are the meter's: areas are continuous (the area of each rectangle,
//! clipped), not counts of the fragments the rasteriser makes. Helper lanes (the 2 × 2 quads
//! a GPU shades at edges), edge rasterisation (which pixels an edge through a pixel takes)
//! and the GPU's own culling are not modelled. A primitive counts where it is rasterised and
//! shaded, whatever it writes there: a quad of negative size covers its area leftwards or
//! upwards, though its shader writes zero alpha there.
//!
//! [`Scene::cost`](crate::scene::Scene::cost) is the scene with every stage off, so
//! `opaque_flat` and `hidden` are zero. [`Scene::cost_for`](crate::scene::Scene::cost_for) is
//! the scene as the renderer draws it under a config. Under the clamped pipelines of stage 1 a
//! quad, shadow, glyph or colour glyph no longer rasterises its area outside the snapped clip; a
//! line inside its clip shades its whole quad on the surface in `line`; and line batches split
//! into runs. Instances, bytes, batches and clip runs do not change. Under the opaque path of
//! stage 2 (`opaque`) the frame is the cut one: interiors are `opaque_flat`, strips keep their
//! quad's class, and with depth the area under a later interior is `hidden`.

use std::mem::size_of;

use crate::clip::{PixelRect, snap_clip};
use crate::draw_plan::GlassForm;
use crate::draw_plan::picture_runs;
use crate::geometry::{Rect, Size};
use crate::instances::PictureInstance;
use crate::instances::{
    ColorGlyphInstance, GlassInstance, GlyphInstance, LineInstance, QuadInstance, ShadowInstance,
    glass_fallback_quad,
};
use crate::lines::{LineRoute, extra_line_draws};
use crate::pack::opaque::{FrameOrdering, RunCount, Split, frame_ordering};
use crate::renderer_config::{OpaquePathPlan, RendererConfig};
use crate::scene::{
    Bounds, Clipped, ColorGlyph, Glyph, Kind, LINE_FEATHER_PAD, Line, Quad, Scene, Shadow,
    line_half_width, shadow_extent,
};

use crate::scene::Picture;

pub use self::glass::GlassCost;
use self::opaque::{Region, RunTally};

/// The instances of one class and the area they shade.
///
/// New fields may be added, so outside this crate a value is made with [`ClassCost::new`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ClassCost {
    /// How many instances shade pixels in this class.
    pub instances: usize,
    /// The area they shade, in square physical pixels, summed over the instances.
    pub area_px: f64,
}

impl ClassCost {
    /// A class of `instances` instances that shade `area_px` square physical pixels.
    pub const fn new(instances: usize, area_px: f64) -> Self {
        Self { instances, area_px }
    }

    fn add(&mut self, area_px: f64) {
        self.instances += 1;
        self.area_px += area_px;
    }
}

/// What one frame's scene costs, by where each pixel is shaded: [`Scene::cost`] makes one.
///
/// Areas are in square physical pixels, counted as continuous areas and not as the fragments
/// a GPU runs; the [module](crate::cost) states the limits. Every
/// instance the frame draws is in exactly one of the eight shaded classes, and [`hidden`](Self::hidden)
/// is the area taken out of them. New fields may be added, so
/// outside this crate a value is made with [`FrameCost::new`] and its fields are set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FrameCost {
    /// Opaque interiors drawn without blending, under stage 2: each is an instance of the opaque
    /// pipeline, over whole pixels. Zero when the stage is off and from [`Scene::cost`].
    pub opaque_flat: ClassCost,
    /// Quads with no radius and no visible border, opaque or not.
    pub blended_plain: ClassCost,
    /// Quads with a radius or a visible border.
    pub rounded: ClassCost,
    /// Shadows, over their blurred extent.
    pub shadow: ClassCost,
    /// Grey-atlas glyphs, over their whole rectangles.
    pub glyph: ClassCost,
    /// Colour-atlas glyphs, over their whole rectangles.
    pub color_glyph: ClassCost,
    /// Lines, over the shader's rotated rectangle.
    pub line: ClassCost,
    /// Pictures, over their rectangles: the rounded quad's coverage and a texture read. No
    /// calibration scene measures this class, so the gallery's model prices it with a stand-in
    /// weight, the rounded quad's.
    pub picture: ClassCost,
    /// Rasterised on the surface but outside the instance's clip, so discarded; its
    /// instances are those with any such area.
    pub outside_clip: ClassCost,
    /// The area of fragments that the depth test rejects before they are shaded, because the
    /// interior of a later primitive covers their pixels (stage 2 with depth). The area is
    /// taken out of the class the fragments would be shaded in, so it is in no other class and
    /// not in [`FrameCost::overdraw`]; its `instances` are the instances with any such area,
    /// counted in their class too. A fragment is counted for each primitive under the interior:
    /// three primitives under one pixel of an interior are 3 px². Interiors hidden under a nearer
    /// interior stay in `opaque_flat`. Zero in runs, where nothing is hidden, and when the stage
    /// is off.
    pub hidden: ClassCost,
    /// The surface's area, in square physical pixels.
    pub surface_px: f64,
    /// Every instance the frame draws: the scene's, and under stage 2 an opaque quad with an
    /// interior is its interior and its strips.
    pub instances: usize,
    /// The bytes of instance data the frame uploads: each instance's size, summed.
    pub instance_bytes: u64,
    /// The scene's batches.
    pub batches: usize,
    /// Draw calls: one per batch, one more for each change of slot among the pictures of a batch,
    /// and under the clamped pipelines one more for each change of route among the lines of a
    /// batch ([`Scene::cost_for`]). Under stage 2 the quads are drawn
    /// by run, not by batch, as the draw plan draws them: a run that reaches into the next quad
    /// batch is one draw. Each run with strips or whole quads is one draw; in runs each run with
    /// an interior is one more, and with depth the interiors are one more draw in all.
    pub draws: usize,
    /// Runs of instances under one clip in a batch: a run ends where the clip, intersected
    /// with the surface, changes, and every batch starts one.
    pub clip_runs: usize,
    /// What the glass pass costs for the scene's glass surfaces. From [`Scene::cost`] and
    /// [`Scene::cost_for`], and on a backend that does not run the pass, it is what the pass would
    /// cost: the classes, counts and areas above hold each surface as the fallback quad it is drawn
    /// as, and none of this. On a backend that runs it, a surface drawn as glass is one of
    /// [`FrameCost::instances`] and in no class: its pixels are here.
    pub glass: GlassCost,
}

impl FrameCost {
    /// A cost of nothing: every count and area 0.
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

    /// The area every class shades, summed, over the surface's area: 1.0 means each pixel is
    /// shaded once on average, 2.0 twice. The clear of the surface and the area outside clips
    /// are not counted. It is 0.0 for an empty scene and for a surface with no area.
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
    /// How many times a cost was computed on this thread ([`Scene::cost`] and
    /// [`Scene::cost_for`] both count): a test reads it before and after to
    /// tell whether code that should not compute a cost did (a test seam, compiled only for
    /// tests; it changes nothing the function returns).
    pub(crate) static COST_CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl Scene {
    /// What drawing this scene on a surface of `surface` physical pixels costs with every
    /// renderer stage off, walked in batch order. It allocates nothing, so a host can read it
    /// every frame. [`Scene::cost_for`] gives the cost under a config.
    pub fn cost(&self, surface: Size) -> FrameCost {
        self.cost_routed(surface, ClipRouting::FragmentTest, GlassForm::Fallback)
    }

    /// What drawing this scene on a surface of `surface` physical pixels costs as the renderer
    /// draws it under `config`, walked in batch order. It allocates nothing. With the opaque
    /// path of stage 2 on, it also finds the interiors and the area they hide, which takes time
    /// for each pair of a primitive and a later quad whose bounds meet: it is for tests and
    /// tools, not for every frame of a host.
    ///
    /// With [`RendererStage::ClampedClip`](crate::renderer_config::RendererStage::ClampedClip)
    /// on, and [`RendererStage::PositionCoordinates`](crate::renderer_config::RendererStage::PositionCoordinates)
    /// on too (both are on by default; the backend ignores stage 1 without 0b), the clamped
    /// pipelines draw:
    ///
    /// - a quad, shadow, glyph or colour glyph is cut to the clip snapped to whole pixels
    ///   (`clip::snap_clip`) before it is rasterised, so it shades its area inside the snapped
    ///   clip and none of it is outside the clip. The snapped clip holds the pixels the clip
    ///   test keeps, which can be up to half a pixel more than the clip's own area on each
    ///   edge, so a class's area can be larger than under [`Scene::cost`] while the total
    ///   rasterised (the classes plus [`FrameCost::outside_clip`]) is not;
    /// - a line whose quad lies inside its snapped clip draws with no clip test and shades its
    ///   whole quad on the surface; a line that crosses its clip keeps the test, the same areas
    ///   and the same outside-clip area as under [`Scene::cost`];
    /// - a line batch draws as one draw per run of lines of one route, in the order they were
    ///   pushed, so [`FrameCost::draws`] is higher by one for each change of route.
    ///
    /// With the opaque path ([`RendererStage::OpaquePath`](crate::renderer_config::RendererStage::OpaquePath))
    /// on as well (it is by default, so [`RendererConfig::new`] prices this), and the two stages
    /// above on too (the backend ignores it without them), the frame is the one the packer cuts:
    ///
    /// - an opaque quad with an interior is a flat interior, counted in
    ///   [`FrameCost::opaque_flat`], and up to four strips in the quad's own class, each over
    ///   the part of the quad inside the strip, so the quad's area is the same in total;
    /// - with depth, the area of every other instance under the interior of a later quad is
    ///   [`FrameCost::hidden`], out of its class. Depth orders the frame unless the config
    ///   forces runs (the lab's `RendererConfig::with_depth(false)`, honoured only when the config
    ///   allows the lab override) or the frame needs more paint-order numbers than depth holds; a
    ///   config that leaves it open is priced with depth, as a device that has it draws;
    /// - [`FrameCost::instances`] and [`FrameCost::instance_bytes`] are the cut frame's, and
    ///   [`FrameCost::draws`] counts the runs the packer closes, found by the packer's own run
    ///   rule.
    ///
    /// With any of the three stages off, the stages that are on decide the result. The model
    /// sees no ring, so it counts every line, as [`Scene::cost`] counts every instance; a frame
    /// whose ring drops lines draws fewer line runs, and a cut frame that does not fit its slice
    /// of the ring is packed unsplit but priced here as cut. Without the opaque path,
    /// instances, bytes, batches and clip runs do not depend on the config.
    ///
    /// It prices what the config asks for. A device that cannot make stage 0b's pipelines or
    /// the clamped set draws as [`Scene::cost`] prices.
    pub fn cost_for(&self, surface: Size, config: &RendererConfig) -> FrameCost {
        let routing = ClipRouting::of(config, u32::MAX);
        let fallback = GlassForm::Fallback;
        self.cost_walk(surface, routing, fallback, opaque_ordering(self, config))
    }

    /// [`Scene::cost_for`] with stages 0b, 1 and 2 on and the frame drawn in runs, whatever depth the
    /// device has: a frame in runs hides nothing, so every class has its whole area.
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

    /// [`Scene::cost_for`] with the routing itself, which also says how many lines the ring
    /// kept, and how the glass surfaces are drawn: the backend reports what it draws with. The
    /// opaque path is not priced.
    pub(crate) fn cost_routed(
        &self,
        surface: Size,
        routing: ClipRouting,
        glass: GlassForm<'_>,
    ) -> FrameCost {
        self.cost_walk(surface, routing, glass, None)
    }

    /// The walk behind both: `opaque` is how the opaque path orders the frame, `None` for a
    /// frame that is not cut.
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
        // The quads of the batches walked so far: a primitive of another kind is drawn after
        // them and before the quads that follow.
        let mut quads_before = 0;
        let mut tally = opaque.map(RunTally::new);
        self.for_each_batch(|batch| {
            cost.batches += 1;
            let mut run = None;
            let quad_batch = batch.kind == Kind::Quad;
            // Under the opaque path the draws of a quad batch are its runs', counted below: a
            // run that reaches into the next quad batch is drawn once.
            if batch.kind == Kind::Glass {
                cost.draws += glass.runs(batch.range.clone(), u32::MAX).count();
            } else if !(quad_batch && tally.is_some()) {
                cost.draws += 1;
            }
            // A picture batch draws once for each run of one slot, as the draw plan draws it.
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
    /// The draws of the cut frame's quads, as the draw plan makes them: a run with pieces is one
    /// draw of them; in a frame drawn in runs a run with interiors is one more, and with depth
    /// pass A draws every interior in one instanced draw.
    fn add_run_draws(&mut self, ordering: FrameOrdering, runs: RunCount) {
        self.draws += runs.with_pieces;
        match ordering {
            FrameOrdering::Runs => self.draws += runs.with_interiors,
            FrameOrdering::Depth => self.draws += usize::from(self.opaque_flat.instances > 0),
        }
    }
}

/// How `config` has the opaque path order `scene`, or `None` when the path is not in use.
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

/// How the clip reaches the pixels in a cost: in each fragment shader, or in the clamped
/// pipelines of stage 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipRouting {
    /// Every fragment stage tests its pixel against the clip: today's pipelines and stage 0b's.
    FragmentTest,
    /// The clamped set draws. `kept_lines` is how many lines the ring keeps; the lines past it
    /// are not drawn, so they add no draw.
    Clamped { kept_lines: u32 },
}

impl ClipRouting {
    /// The routing the config asks for, with `kept_lines` lines kept: clamped exactly when
    /// `RendererConfig::clamps_clip` says so. The backend draws differently from this when
    /// stage 0b's pipelines or the clamped set could not be made.
    pub(crate) fn of(config: &RendererConfig, kept_lines: u32) -> Self {
        if config.clamps_clip() {
            Self::Clamped { kept_lines }
        } else {
            Self::FragmentTest
        }
    }
}

/// What a cost walk reads besides the instance.
#[derive(Clone, Copy)]
struct View<'s> {
    /// The surface as bounds.
    screen: Bounds,
    surface: Size,
    /// Whether the clamped pipelines draw.
    clamped: bool,
    /// The scene being priced.
    scene: &'s Scene,
    /// How its glass surfaces are drawn.
    glass: GlassForm<'s>,
    /// How the opaque path orders the frame; `None` when the frame is not cut.
    opaque: Option<FrameOrdering>,
    /// For the instance being priced: the scene's quads from this index on are drawn after it.
    later_quads: usize,
}

/// The class a pixel of an instance is shaded in.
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
    /// Adds instance `i` of `kind`'s list and returns its clip.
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
                self.add_shadow(&s.item, s.clip, view);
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
                self.add_picture(&p.item, p.clip, view);
                p.clip
            }
            // Drawn as its fallback quad, which the packer never cuts, or as glass, whose pixels are
            // in the pass's own numbers. Those are the model of a frame that does not run the pass
            // too; one that does holds none for a surface its plan did not place.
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
                self.add_glyph(&g.item, g.clip, view);
                g.clip
            }
            Kind::ColorGlyph => {
                let g = &scene.color_glyphs[i];
                self.add_color_glyph(&g.item, g.clip, view);
                g.clip
            }
        }
    }

    fn add_shadow(&mut self, s: &Shadow, clip: Rect, view: View) {
        let extent = shadow_extent(s);
        self.record::<ShadowInstance>(Class::Shadow, rect_areas(extent, clip, view));
        self.hide(Class::Shadow, view, || {
            Region::Rect(kept_bounds(extent, clip, view))
        });
    }

    /// Adds quad `q`; `cut` is how the packer cuts it, when the opaque path is on.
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
        self.record::<QuadInstance>(class, rect_areas(q.item.bounds, q.clip, view));
        self.hide(class, view, || {
            Region::Rect(kept_bounds(q.item.bounds, q.clip, view))
        });
    }

    fn add_line(&mut self, l: &Line, clip: Rect, view: View) {
        let quad = line_quad(l);
        let raster = polygon_area_in(&quad, view.screen);
        // A line the clamped set draws with no clip test shades its whole quad on the surface.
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

    fn add_glyph(&mut self, g: &Glyph, clip: Rect, view: View) {
        let areas = rect_areas(g.bounds, clip, view);
        self.record::<GlyphInstance>(Class::Glyph, areas);
        self.hide(Class::Glyph, view, || {
            Region::Rect(kept_bounds(g.bounds, clip, view))
        });
    }

    fn add_color_glyph(&mut self, g: &ColorGlyph, clip: Rect, view: View) {
        let areas = rect_areas(g.bounds, clip, view);
        self.record::<ColorGlyphInstance>(Class::ColorGlyph, areas);
        self.hide(Class::ColorGlyph, view, || {
            Region::Rect(kept_bounds(g.bounds, clip, view))
        });
    }

    fn add_picture(&mut self, p: &Picture, clip: Rect, view: View) {
        let areas = rect_areas(p.bounds, clip, view);
        self.record::<PictureInstance>(Class::Picture, areas);
        self.hide(Class::Picture, view, || {
            Region::Rect(kept_bounds(p.bounds, clip, view))
        });
    }

    /// Counts one instance of type `T` in `class`, with its `(clipped, raster)` areas: the
    /// clipped area is shaded in the class, the rest of the raster area is outside the clip.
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

/// Whether a quad runs more than the plain rectangle's maths: a radius, or a border that
/// shows (a width and a colour that is not transparent).
fn is_rounded(q: &Quad) -> bool {
    let border_shows = q.border_width != 0.0 && q.border.3 != 0;
    border_shows || q.radii.iter().any(|r| *r != 0.0)
}

/// The `(clipped, raster)` areas of a rectangle the rasteriser covers: inside the clip and
/// the surface, and inside the surface alone. A negative size covers leftwards or upwards.
///
/// For the clamped pipelines the rectangle is cut to the snapped clip before it is
/// rasterised, so the area rasterised is the area inside the snapped clip and none of it is
/// outside the clip.
fn rect_areas(extent: Rect, clip: Rect, view: View) -> (f64, f64) {
    if view.clamped {
        let kept = area(kept_bounds(extent, clip, view));
        return (kept, kept);
    }
    let covered = Bounds::covered(extent);
    // Checked before intersecting: `f32::max` and `min` would replace a NaN edge with the
    // other rectangle's edge.
    if covered.is_empty() {
        return (0.0, 0.0);
    }
    let raster = covered.intersect(view.screen);
    let clipped = raster.intersect(Bounds::of(clip));
    (area(clipped), area(raster))
}

/// What a clamped pipeline rasterises of `extent`: the part on the surface and inside the
/// snapped clip. Empty when the extent has no area or is NaN.
fn kept_bounds(extent: Rect, clip: Rect, view: View) -> Bounds {
    let covered = Bounds::covered(extent);
    // Checked before intersecting, as in `rect_areas`.
    if covered.is_empty() {
        return Bounds::default();
    }
    covered
        .intersect(view.screen)
        .intersect(snapped_bounds(clip, view.surface))
}

/// The pixels `clip` keeps on `surface` (`snap_clip`) as bounds; they hold no area when it
/// keeps none.
fn snapped_bounds(clip: Rect, surface: Size) -> Bounds {
    pixel_bounds(snap_clip(clip.to_array(), surface))
}

/// The whole pixels of `rect` as bounds.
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
    // Widened first: an f32 difference of two far edges rounds.
    (f64::from(b.x1) - f64::from(b.x0)) * (f64::from(b.y1) - f64::from(b.y0))
}

/// Vertices of a convex polygon clipped to an axis-aligned box: a quadrilateral cut by four
/// edges has at most 8, so it fits on the stack.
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

/// The quad `line.wgsl`'s vertex shader draws for `l`, corners in order around it: the
/// segment's own rectangle grown by the drawn half-width plus [`LINE_FEATHER_PAD`] on every
/// side, turned along the segment. A zero-length line takes the direction (1, 0), as the
/// shader does. The stage 1 line router reads its corners too (`lines::line_inside_clip`).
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

/// The area of `polygon` (convex) inside `b`.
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

/// Sutherland–Hodgman against one edge: the part of `polygon` with coordinate `axis` at or
/// above `at` (`keep_above`), or at or below it.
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

/// The area of a simple polygon from its vertices in order.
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
