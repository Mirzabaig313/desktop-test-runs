//! The whole glass pass on the CPU: the steps of the glass plan (`draw_plan/glass/mod.rs`) in its
//! order, then the main pass with each planned surface composited from its blurred backdrop.
//!
//! The surfaces of a layer share one target, and all pages one image that is cleared only as far as
//! each pass goes, as on the GPU. So a read outside a surface's own place shows as wrong pixels.

use super::composite::{LayerRungs, glass_fs_main, glass_vs_main};
use super::{Rounding, Texels, rounded, run_pass};
use crate::clip::PixelRect;
use crate::color::Rgba;
use crate::damage::FrameFacts;
use crate::draw_plan::glass::{BackdropKeys, GlassPlan, GlassStep, PageStrip};
use crate::geometry::Size;
use crate::glass::{DEEPEST_LEVEL, Pass, level_region, level_size, rung_level};
use crate::instances::GlassInstance;
use crate::picture_plan::PictureStamps;
use crate::scene::{Kind, Scene};
use crate::testing::reference::coordinates::Coordinates;
use crate::testing::reference::raster::for_each_fragment;
use crate::testing::reference::shaders::SurfacePx;
use crate::testing::reference::target::Target;
use crate::testing::reference::{Image, ReferenceAtlases, clear_pixel, draw_instance, rect_of};
use crate::testing::{InstanceData, instances};

/// What a frame's glass plan holds ([`GlassFrames::plan`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GlassFrame {
    /// The glass layers. The surfaces of one share a backdrop.
    pub layers: usize,
    /// The layers that keep the last frame's backdrop.
    pub reused_layers: usize,
    /// The surfaces drawn as glass.
    pub glass_surfaces: usize,
    /// The surfaces drawn as their fallback quad: marked with
    /// [`Glass::fallback_only`](crate::scene::Glass::fallback_only), over a [secret
    /// picture](crate::scene::Picture::secret), off the surface or past a bound of the plan.
    pub fallback_surfaces: usize,
}

/// Plans frame after frame, as a backend with the glass pass does, to tell which backdrops it would
/// keep. It draws nothing.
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
    /// No frame so far, so every layer of the first one is blurred.
    pub fn new() -> GlassFrames {
        GlassFrames {
            plan: GlassPlan::new(),
            keys: BackdropKeys::new(),
        }
    }

    /// Plans the next frame, `scene` over `surface` px cleared to `clear`, and takes it as drawn.
    /// After a frame with atlas uploads (`atlas_uploaded`) no earlier backdrop is kept. Every
    /// picture counts as decoded, and a new
    /// [`Picture::generation`](crate::scene::Picture::generation) is a new picture.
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
        // There are no slots here, so every picture counts as drawn.
        let slots = &PictureStamps::ALL;
        self.plan.make((scene, slots), facts, &mut self.keys);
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

struct Frame<'a> {
    scene: &'a Scene,
    data: &'a InstanceData,
    atlases: &'a ReferenceAtlases,
    plan: &'a GlassPlan,
}

/// Draws `scene` over a surface of `surface` px cleared to `clear` with the glass pass. A surface
/// that the glass plan does not place is drawn as its fallback quad. A scene with no glass gives
/// the image of [`render`](super::super::render).
pub fn render_glass(
    scene: &Scene,
    clear: Rgba,
    surface: Size,
    atlases: &ReferenceAtlases,
) -> Image {
    rendered(GlassPlan::new(), scene, (clear, surface), atlases)
}

/// [`render_glass`] with every page drawn whole.
#[cfg(test)]
pub(crate) fn render_on_whole_pages(
    scene: &Scene,
    (clear, surface): (Rgba, Size),
    atlases: &ReferenceAtlases,
) -> Image {
    let mut plan = GlassPlan::new();
    plan.whole_pages = true;
    rendered(plan, scene, (clear, surface), atlases)
}

fn rendered(
    mut plan: GlassPlan,
    scene: &Scene,
    (clear, surface): (Rgba, Size),
    atlases: &ReferenceAtlases,
) -> Image {
    let facts = FrameFacts {
        surface,
        clear,
        atlas_uploaded: false,
    };
    let slots = atlases.pictures.stamps();
    plan.make((scene, slots), facts, &mut BackdropKeys::new());
    let data = instances(scene);
    let frame = Frame {
        scene,
        data: &data,
        atlases,
        plan: &plan,
    };
    let backdrops = blurred_backdrops(&frame, clear);
    composited(&frame, clear, surface, &backdrops)
}

/// Draws `before`, then `now` as a backend that keeps its targets does. Returns the second image
/// and which layers were kept.
#[cfg(test)]
pub(crate) fn render_after(
    before: &Scene,
    now: &Scene,
    (clear, surface): (Rgba, Size),
    atlases: &ReferenceAtlases,
) -> (Image, Vec<bool>) {
    let facts = FrameFacts {
        surface,
        clear,
        atlas_uploaded: false,
    };
    let (mut plan, mut keys) = (GlassPlan::new(), BackdropKeys::new());
    let mut draw = |scene: &Scene, held: &[LayerRungs]| {
        plan.make((scene, atlases.pictures.stamps()), facts, &mut keys);
        keys.commit();
        let data = instances(scene);
        let frame = Frame {
            scene,
            data: &data,
            atlases,
            plan: &plan,
        };
        let mut rungs = blurred_backdrops(&frame, clear);
        rungs.resize_with(plan.layers().len(), LayerRungs::none);
        let kept: Vec<bool> = plan.layers().iter().map(|layer| layer.reused()).collect();
        for i in (0..kept.len()).filter(|&i| kept[i]) {
            rungs[i] = held[i].clone();
        }
        (composited(&frame, clear, surface, &rungs), rungs, kept)
    };
    let (_, held, _) = draw(before, &[]);
    let (image, _, kept) = draw(now, &held);
    (image, kept)
}

/// The main pass, with each glass surface read from its layer's `rungs`.
fn composited(frame: &Frame<'_>, clear: Rgba, surface: Size, rungs: &[LayerRungs]) -> Image {
    let mut target = Target::new(Image::filled(surface, clear_pixel(clear)));
    frame.scene.for_each_batch(|batch| {
        for i in batch.range {
            let i = i as usize;
            match (batch.kind, frame.plan.layer_of(i)) {
                (Kind::Glass, Some(layer)) => {
                    let mut instance = frame.data.glass[i];
                    frame.plan.place(i, &mut instance);
                    draw_glass(&mut target, &instance, &rungs[layer]);
                }
                (kind, _) => draw_position(&mut target, frame, (kind, i)),
            }
        }
    });
    target.finish().image
}

/// Draws instance `i` of `kind` (`at`), glass as its fallback quad.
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

/// Stands for what earlier frames left on the page: a colour no scene has by chance.
const OLD_PAGE: [u8; 4] = [255, 0, 255, 255];

/// The rungs of each glass layer after the plan's steps.
fn blurred_backdrops(frame: &Frame<'_>, clear: Rgba) -> Vec<LayerRungs> {
    let mut steps = Vec::new();
    frame.plan.steps(&mut |step| steps.push(step));
    let mut page = Image::filled(frame.plan.page_target(), OLD_PAGE);
    let mut layers = Vec::new();
    let mut steps = steps.into_iter().peekable();
    while let Some(GlassStep::BackdropBegin { layer, target }) = steps.next() {
        // A layer without steps has no surface that fits its target, and none reads it.
        layers.resize_with(usize::from(layer), LayerRungs::none);
        let mut half = Texels::zeroed(target.w, target.h);
        while let Some(GlassStep::PageBegin { extent, .. }) =
            steps.next_if(|step| matches!(step, GlassStep::PageBegin { .. }))
        {
            let keep;
            (page, keep) = drawn_strips(frame, page, (extent, clear), &mut steps);
            if !keep {
                half = Texels::zeroed(target.w, target.h);
            }
            let texels = Texels::of_image(&page);
            while let Some(GlassStep::ShrinkStrip { surface, strip }) =
                steps.next_if(|step| matches!(step, GlassStep::ShrinkStrip { .. }))
            {
                shrink(&texels, &strip_of(frame, surface, strip), &mut half);
            }
        }
        let blurring: Vec<GlassStep> = steps
            .by_ref()
            .take_while(|step| !matches!(step, GlassStep::BackdropEnd { .. }))
            .collect();
        layers.push(blur_places(half, frame.plan, &blurring));
    }
    layers
}

fn strip_of(frame: &Frame<'_>, surface: u16, strip: u16) -> PageStrip {
    let strip = frame.plan.strip(surface, strip);
    strip.expect("a step names a strip of the plan")
}

/// One pass over the page: clears the first `extent` pixels and draws up to the shrink. Returns the
/// page, and whether the shrink keeps what its target holds.
fn drawn_strips(
    frame: &Frame<'_>,
    page: Image,
    (extent, clear): (Size, Rgba),
    steps: &mut impl Iterator<Item = GlassStep>,
) -> (Image, bool) {
    let mut target = Target::new(page);
    let cleared = PixelRect {
        x: 0,
        y: 0,
        w: extent.w,
        h: extent.h,
    };
    target.load_inside(&[cleared], &[], clear_pixel(clear));
    for step in steps {
        match step {
            GlassStep::BackdropDraw {
                surface,
                strip,
                kind,
                first,
                count,
                ..
            } => {
                let strip = strip_of(frame, surface, strip);
                target.draw_backdrop_of(SurfacePx::Page(strip.target_corner()), strip.place);
                for i in first..first + count {
                    draw_position(&mut target, frame, (kind, i as usize));
                }
            }
            GlassStep::ShrinkBegin { keep, .. } => return (target.finish().image, keep),
            other => panic!("no step of a pass over the page: {other:?}"),
        }
    }
    panic!("a pass over the page ends in its shrink");
}

/// `fs_main` of blur_shrink.wgsl over `strip`'s region of `half`. Each texel is one bilinear read
/// between four pixels, held inside the strip.
fn shrink(page: &Texels, strip: &PageStrip, half: &mut Texels) {
    let [left, top, right, bottom] = strip.held_on_target().map(|edge| edge as f32);
    let origin = strip.shrink_origin();
    for y in strip.region.rows() {
        for x in strip.region.columns() {
            let at = |v: u32, axis: usize| (v as f32 + 0.5) * 2.0 + origin[axis];
            let value = page.bilinear(
                at(x, 0).clamp(left + 0.5, right - 0.5),
                at(y, 1).clamp(top + 0.5, bottom - 0.5),
            );
            half.set(x, y, rounded(value));
        }
    }
}

/// The rungs after the blur `steps`. A pass up writes over the level it goes up into, and rung 1
/// has a texture of its own.
fn blur_places(backdrop: Texels, plan: &GlassPlan, steps: &[GlassStep]) -> LayerRungs {
    let half = Size {
        w: backdrop.width,
        h: backdrop.height,
    };
    let empty = |level: u8| {
        let size = level_size(half, level);
        Texels::zeroed(size.w, size.h)
    };
    let mut levels: Vec<Texels> = (0..=DEEPEST_LEVEL).map(empty).collect();
    levels[0] = backdrop;
    let mut light_blur = empty(0);
    let mut open = (Pass::Down, 0);
    for step in steps {
        match *step {
            GlassStep::Blur { pass, source, .. } => open = (pass, source),
            GlassStep::BlurRegion { surface } => {
                let place = plan.surfaces()[usize::from(surface)].region;
                if open == (Pass::Up, 1) {
                    let regions = (level_region(place, 1), place);
                    let textures = (&levels[1], &mut light_blur);
                    run_pass(Pass::Up, textures, regions, Rounding::EachLevel);
                } else {
                    blur_place(&mut levels, open, place);
                }
            }
            ref other => panic!("no blur step: {other:?}"),
        }
    }
    LayerRungs { levels, light_blur }
}

/// One pass over one surface's `place`, from level `source` to the one below it, or up to rung
/// `source`.
fn blur_place(levels: &mut [Texels], (pass, source): (Pass, u8), place: PixelRect) {
    let to = match pass {
        Pass::Down => source + 1,
        Pass::Up => rung_level(source),
    };
    let mut out = std::mem::replace(&mut levels[usize::from(to)], Texels::zeroed(0, 0));
    let regions = (level_region(place, source), level_region(place, to));
    let from = &levels[usize::from(source)];
    run_pass(pass, (from, &mut out), regions, Rounding::EachLevel);
    levels[usize::from(to)] = out;
}

fn draw_glass(target: &mut Target, glass: &GlassInstance, rungs: &LayerRungs) {
    let varying = glass_vs_main(glass);
    let (size, pass) = (target.size(), target.pass());
    for_each_fragment(rect_of(glass.bounds), size, pass, |x, y, position| {
        if let Some(color) = glass_fs_main(&varying, position, rungs) {
            target.write(x, y, color, false);
        }
    });
}
