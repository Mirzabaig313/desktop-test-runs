//! The whole glass pass on the CPU: the steps of the glass plan (`draw_plan/glass/mod.rs`), in its
//! order, then the main pass with each planned surface composited from its blurred backdrop.
//!
//! Each glass layer's target is one image with every surface's place in it, as the GPU's is, so a draw
//! that is not scissored to its place, or a tap or a read that is not clamped to it, shows here as the
//! wrong pixels, not as a panic. The target is the 8-bit sRGB one the GPU draws into; a blur pass
//! reads one level and writes its neighbour in place, each level's texels rounded as the target
//! stores them.
//!
//! [`render_glass`] plans each frame on its own. [`GlassFrames`] plans frame after frame and keeps the
//! backdrop keys between them as a backend does, to tell which glass layers a backend would not blur
//! again.

use super::composite::{glass_fs_main, glass_vs_main};
use super::{Rounding, Texels, run_pass};
use crate::clip::PixelRect;
use crate::color::Rgba;
use crate::damage::FrameFacts;
use crate::draw_plan::glass::{BackdropKeys, GlassPlan, GlassStep};
use crate::geometry::Size;
use crate::glass::{MAX_BLUR_LEVELS, Pass, level_region, level_size};
use crate::instances::GlassInstance;
use crate::scene::{Kind, Scene};
use crate::testing::reference::coordinates::Coordinates;
use crate::testing::reference::raster::for_each_fragment;
use crate::testing::reference::shaders::SurfacePx;
use crate::testing::reference::target::Target;
use crate::testing::reference::{Image, ReferenceAtlases, clear_pixel, draw_instance, rect_of};
use crate::testing::{InstanceData, instances};

/// What a frame's glass plan holds, in numbers ([`GlassFrames::plan`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GlassFrame {
    /// The glass layers: the surfaces of one share a backdrop target.
    pub layers: usize,
    /// The layers whose backdrop is the last frame's, which are not drawn and blurred again.
    pub reused_layers: usize,
    /// The surfaces drawn as glass.
    pub glass_surfaces: usize,
    /// The surfaces drawn as their fallback quad: marked so
    /// ([`Glass::fallback_only`](crate::scene::Glass::fallback_only)), off the surface, or past one
    /// of the plan's bounds.
    pub fallback_surfaces: usize,
}

/// The glass plans of frames that follow one another, with the backdrop keys kept from one to the
/// next as a backend that runs the glass pass keeps them. It draws nothing.
pub struct GlassFrames {
    plan: GlassPlan,
    keys: BackdropKeys,
}

impl Default for GlassFrames {
    fn default() -> Self {
        GlassFrames::new()
    }
}

impl GlassFrames {
    /// No frame so far: every layer of the first one is drawn and blurred.
    pub fn new() -> GlassFrames {
        GlassFrames {
            plan: GlassPlan::new(),
            keys: BackdropKeys::new(),
        }
    }

    /// Plans the next frame, `scene` over `surface` px cleared to `clear`, and takes it as drawn.
    /// `atlas_uploaded` says whether the frame carries atlas uploads, after which no earlier
    /// backdrop is used again.
    pub fn plan(
        &mut self,
        scene: &Scene,
        clear: Rgba,
        surface: Size,
        atlas_uploaded: bool,
    ) -> GlassFrame {
        let facts = FrameFacts {
            surface,
            clear,
            atlas_uploaded,
        };
        self.plan.make(scene, facts, &mut self.keys);
        self.keys.commit();
        let layers = self.plan.layers();
        let surfaces = scene.instance_counts()[Kind::Glass.index()];
        let fallbacks = (0..surfaces).filter(|&i| self.plan.draws_fallback(i));
        let fallback_surfaces = fallbacks.count();
        GlassFrame {
            layers: layers.len(),
            reused_layers: layers.iter().filter(|layer| layer.reused()).count(),
            glass_surfaces: surfaces - fallback_surfaces,
            fallback_surfaces,
        }
    }
}

/// The frame's inputs, which every draw reads.
struct Frame<'a> {
    scene: &'a Scene,
    data: &'a InstanceData,
    atlases: &'a ReferenceAtlases,
    plan: &'a GlassPlan,
}

/// `scene` over a surface of `surface` px cleared to `clear`, with the glass pass run: each surface
/// the glass plan places is drawn as glass, every other one as its fallback quad.
/// [`render`](super::super::render) draws the same scene with every surface as its fallback, as a
/// backend that does not run the pass does.
///
/// The image is the one [`render`](super::super::render) gives for a scene with no glass. It allocates
/// the image, each glass layer's backdrop target with its blur levels, and the scene's instance
/// arrays.
pub fn render_glass(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
) -> Image {
    let facts = FrameFacts {
        surface,
        clear,
        atlas_uploaded: false,
    };
    let mut plan = GlassPlan::new();
    plan.make(scene, facts, &mut BackdropKeys::new());
    let data = instances(scene);
    let frame = Frame {
        scene,
        data: &data,
        atlases,
        plan: &plan,
    };
    let backdrops = blurred_backdrops(&frame, clear);
    let mut target = Target::new(Image::filled(surface, clear_pixel(clear)));
    scene.for_each_batch(|batch| {
        for i in batch.range {
            let i = i as usize;
            match (batch.kind, plan.layer_of(i)) {
                (Kind::Glass, Some(layer)) => {
                    let mut instance = data.glass[i];
                    plan.place(i, &mut instance);
                    draw_glass(&mut target, &instance, &backdrops[layer]);
                }
                (kind, _) => draw_position(&mut target, &frame, (kind, i)),
            }
        }
    });
    target.finish().image
}

/// Instance `i` of `kind` (`at`) drawn with the position shaders' maths: glass as its fallback quad.
fn draw_position(target: &mut Target, frame: &Frame<'_>, at: (Kind, usize)) {
    draw_instance(
        target,
        frame.scene,
        frame.data,
        at,
        frame.atlases,
        Coordinates::Position,
    );
}

/// Level 0 of each glass layer's target after the plan's steps: each surface's blurred backdrop in
/// its place.
fn blurred_backdrops(frame: &Frame<'_>, clear: Rgba) -> Vec<Texels> {
    let mut steps = Vec::new();
    frame.plan.steps(&mut |step| steps.push(step));
    let mut layers = Vec::new();
    let mut steps = steps.into_iter().peekable();
    while let Some(GlassStep::BackdropBegin { layer, target }) = steps.next() {
        // A layer none of whose surfaces fits its target has no step, and no surface reads it.
        layers.resize_with(usize::from(layer), || Texels::zeroed(0, 0));
        let mut backdrop = Target::new(Image::filled(target, clear_pixel(clear)));
        while let Some(GlassStep::BackdropDraw {
            surface,
            kind,
            first,
            count,
        }) = steps.next_if(|step| matches!(step, GlassStep::BackdropDraw { .. }))
        {
            let placed = &frame.plan.surfaces()[usize::from(surface)];
            backdrop.draw_backdrop_of(SurfacePx::Backdrop(placed.surface_map()), placed.region);
            for i in first..first + count {
                draw_position(&mut backdrop, frame, (kind, i as usize));
            }
        }
        let blurring = steps_until_end(&mut steps);
        layers.push(blur_places(backdrop.finish().image, frame.plan, &blurring));
    }
    layers
}

/// The steps up to the layer's end, which it takes too.
fn steps_until_end(steps: &mut impl Iterator<Item = GlassStep>) -> Vec<GlassStep> {
    steps
        .take_while(|step| !matches!(step, GlassStep::BackdropEnd { .. }))
        .collect()
}

/// `backdrop` (a layer's level 0 as its target holds it) after the blur steps `steps`: each pass
/// over the places of the surfaces whose plan has its level.
fn blur_places(backdrop: Image, plan: &GlassPlan, steps: &[GlassStep]) -> Texels {
    let half = backdrop.size();
    let mut levels: Vec<Texels> = (0..MAX_BLUR_LEVELS)
        .map(|level| {
            let size = level_size(half, level);
            Texels::zeroed(size.w, size.h)
        })
        .collect();
    levels[0] = Texels::decoded(&backdrop);
    let mut open = (Pass::Down, 0);
    for step in steps {
        match *step {
            GlassStep::Blur { pass, source, .. } => open = (pass, source),
            GlassStep::BlurRegion { surface } => {
                let placed = &plan.surfaces()[usize::from(surface)];
                let offset = placed.plan.offset_texels();
                blur_place(&mut levels, open, placed.region, offset);
            }
            ref other => panic!("no blur step: {other:?}"),
        }
    }
    levels.swap_remove(0)
}

/// One pass over one surface's `place`: from level `source` to the one below or above it, in place.
fn blur_place(levels: &mut [Texels], (pass, source): (Pass, u8), place: PixelRect, offset: f32) {
    let to = match pass {
        Pass::Down => source + 1,
        Pass::Up => source - 1,
    };
    let mut out = std::mem::replace(&mut levels[usize::from(to)], Texels::zeroed(0, 0));
    let regions = (level_region(place, source), level_region(place, to));
    let from = &levels[usize::from(source)];
    run_pass(pass, (from, &mut out), regions, offset, Rounding::EachLevel);
    levels[usize::from(to)] = out;
}

/// The glass surface `glass` composited into `target` from its layer's blurred `level`.
fn draw_glass(target: &mut Target, glass: &GlassInstance, level: &Texels) {
    let varying = glass_vs_main(glass);
    let (size, pass) = (target.size(), target.pass());
    for_each_fragment(rect_of(glass.bounds), size, pass, |x, y, position| {
        if let Some(color) = glass_fs_main(&varying, position, level) {
            target.write(x, y, color, false);
        }
    });
}
