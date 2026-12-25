//! The glass pass on Metal. A frame with a surface the glass plan (`draw_plan/glass/mod.rs`) gives a
//! backdrop runs, in a command buffer of its own that is committed before the drawable's, the plan's
//! steps: what lies under each surface drawn again on a page at the surface's own size, shrunk to half size
//! into its layer's target, and the blur over it (`passes.rs`). The main pass then draws each surface with the glass pipeline, which reads
//! the target. A layer whose backdrop is the last frame's has no step, and a frame with no step has
//! no such command buffer.
//!
//! **The targets** (`targets.rs`) are made for the first frame that fills them, one for each glass
//! layer and one page for all, with a light blur only for a layer that reads one, and kept: a frame after it makes none. They hold drawn pixels, so each
//! is zeroed on the GPU before its last reference goes: when a larger one replaces it, when no frame
//! has used it for [`GLASS_TARGET_IDLE_NS`], at a purge, and when the renderer is dropped. The page, which
//! has up to four times the pixels of a surface's half-size backdrop, and each light blur have an idle time
//! of their own: a frame that keeps every backdrop draws on no page.
//!
//! **A surface that turns to its fallback** ([`Glass::fallback_only`](crate::scene::Glass::fallback_only),
//! which the paint walk sets over a secret) leaves nothing of what it showed: in the frame where one may
//! have turned (`draw_plan/glass/marked/mod.rs` compares the frames' surfaces), every target is let go and
//! made again for what is still glass. So while surfaces of both sorts move at once, each frame makes its
//! targets again.
//!
//! **The pipelines** are made for the first frame with glass, on the render thread: that frame took
//! 2.5 to 3.2 ms on an Apple M4 in a release build (2026-12-22; the pipelines alone 0.75 to 1.4 ms,
//! with the system's shader cache warm), under the 8 ms at which they would be made with the
//! renderer. When Metal makes no pipeline or no target, the pass is off for the renderer's life
//! (`GlassPassFailed`, noted once) and every surface draws its fallback.
//!
//! **The limits** ([`GlassPass::limit`]) hold for the backend that presents: a GPU below the floor, or a
//! pass over its budget, turns the pass off for the session (`glass/session/mod.rs`), in every backend that is
//! alive: each asks before it plans a frame. The targets are zeroed by the next frame that is drawn: when
//! the frame that turns the pass off gets no drawable, they keep their pixels until then, a purge or the
//! drop, as they do while nothing on the screen changes. The off-screen renderer has no limits, so that its
//! pictures do not depend on how fast the machine is.

mod passes;
mod pipelines;
mod targets;

use std::time::{Duration, Instant};

use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLCommandBuffer, MTLDevice, MTLGPUFamily, MTLPixelFormat, MTLSamplerState, MTLTexture,
};

use super::atlas::encode_clear;
use super::device::{Device, apple_family};
use super::encode::EncodeFrame;
use super::leak;
use super::pipelines::PipelineState;
use crate::backend::RenderError;
use crate::damage::FrameFacts;
use crate::draw_plan::GlassForm;
use crate::draw_plan::glass::{BackdropKeys, GlassPlan, MAX_GLASS_LAYERS, MarkedSurfaces};
use crate::geometry::Size;
use crate::glass::GlassTime;
use crate::glass::session::{GlassSession, MetalFamilies, has_ended};
use crate::scene::Scene;
use crate::warnings::WarningLog;

#[cfg(test)]
pub(crate) use self::passes::BlurPass;
pub(crate) use self::pipelines::GlassPipelines;
#[cfg(test)]
pub(crate) use self::pipelines::{BACKDROP_MSL, GLASS_MSL};
pub(crate) use self::targets::LayerTarget;
use self::targets::{PageTarget, Texture};

/// How long a layer's target is kept after the last frame that filled it, in nanoseconds. It is
/// checked when a frame is drawn, so nothing wakes for it and a screen at rest keeps its targets.
pub(crate) const GLASS_TARGET_IDLE_NS: i64 = 10_000_000_000;

/// Noted once when Metal makes no glass pipeline or no layer target: the pass is off for the
/// renderer's life and every surface draws its fallback.
pub(crate) const WARN_GLASS_PASS_FAILED: &str = "GlassPassFailed";

/// [`GLASS_TARGET_IDLE_NS`] as the clock measures.
const TARGET_IDLE: Duration = Duration::from_nanos(GLASS_TARGET_IDLE_NS as u64);

/// What the main pass draws one layer's surfaces with.
pub(crate) struct SurfaceDraw<'a> {
    pub(crate) pipeline: &'a PipelineState,
    /// The layer's half-size backdrops.
    pub(crate) backdrop: &'a ProtocolObject<dyn MTLTexture>,
    /// That texture's size in texels.
    pub(crate) size: Size,
    /// The light blur of them, the same size, and the wide ones, a mip level each.
    pub(crate) light_blur: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) wide_blurs: &'a ProtocolObject<dyn MTLTexture>,
    /// What the three are read with.
    pub(crate) sampler: &'a ProtocolObject<dyn MTLSamplerState>,
}

/// What the renderer keeps for the glass pass, and the plan of the frame being drawn.
pub(crate) struct GlassPass {
    /// The main pass's pixel format, which the glass pipeline writes.
    format: MTLPixelFormat,
    /// Off: every surface is drawn as its fallback quad.
    on: bool,
    /// Made for the first frame with glass, as the plan and its lists are: an app with none pays for
    /// neither.
    pipelines: Option<GlassPipelines>,
    plan: Option<Box<GlassPlan>>,
    keys: BackdropKeys,
    targets: [Option<LayerTarget>; MAX_GLASS_LAYERS],
    /// The page the backdrops are drawn on.
    page: Option<PageTarget>,
    /// Textures no later frame uses, to be zeroed by the frame being drawn and dropped once it is
    /// committed.
    retired: Vec<Texture>,
    /// The last frame's glass surfaces, those over a secret apart.
    surfaces: MarkedSurfaces,
    /// The frame being drawn runs the pass.
    running: bool,
    /// The pass went off for good: it stays off for the renderer's life.
    ended: bool,
    /// The session's limits, where the renderer keeps to them.
    session: Option<GlassSession>,
    /// Tests: the next target to be made fails as Metal's would.
    #[cfg(test)]
    pub(crate) fail_next_target: bool,
    /// Tests: the next page to be made fails as Metal's would.
    #[cfg(test)]
    pub(crate) fail_next_page: bool,
    /// Tests: every page is drawn whole ([`GlassPlan`]'s own field), and each pass over the page covers the
    /// whole texture: what the strips and the constrained pass are timed against.
    #[cfg(test)]
    pub(crate) whole_pages: bool,
    #[cfg(test)]
    pub(crate) over_whole_page: bool,
}

impl GlassPass {
    /// A pass that has drawn nothing, for a main pass of `format`. It asks Metal for nothing.
    pub(crate) fn new(format: MTLPixelFormat) -> GlassPass {
        GlassPass {
            format,
            on: true,
            pipelines: None,
            plan: None,
            keys: BackdropKeys::new(),
            targets: [const { None }; MAX_GLASS_LAYERS],
            page: None,
            retired: Vec::new(),
            surfaces: MarkedSurfaces::default(),
            running: false,
            ended: false,
            session: None,
            #[cfg(test)]
            fail_next_target: false,
            #[cfg(test)]
            fail_next_page: false,
            #[cfg(test)]
            whole_pages: false,
            #[cfg(test)]
            over_whole_page: false,
        }
    }

    /// Turns the pass on or off for the frames that follow: off, every surface is drawn as its
    /// fallback quad, and the targets go as they do when no glass is drawn.
    pub(crate) fn set_on(&mut self, on: bool) {
        self.on = on && !self.ended;
        // The frames in between tell the keys of no atlas upload.
        self.keys.clear();
    }

    /// [`GlassPass::limit`] by what `device` answers.
    pub(crate) fn limit_on(&mut self, device: &Device, warnings: &mut WarningLog) {
        let families = MetalFamilies {
            apple: apple_family(device),
            mac2: device.supportsFamily(MTLGPUFamily::Mac2),
        };
        self.limit(families, warnings);
    }

    /// Holds the pass to the session's limits from here on: on a GPU below the floor, and in a session
    /// whose glass has ended, the pass is off before its first frame.
    pub(crate) fn limit(&mut self, families: MetalFamilies, warnings: &mut WarningLog) {
        self.session = GlassSession::start(families.draw_glass(), warnings);
        if self.session.is_none() {
            self.turn_off();
        }
    }

    /// Whether the pass needs the GPU time of its command buffers.
    pub(crate) fn is_timed(&self) -> bool {
        self.session.is_some()
    }

    /// Counts the times of earlier frames' glass work against the budget. The one that passes it
    /// turns the pass off, before the frame about to be drawn is planned: that frame draws every surface
    /// as its fallback, and zeroes and lets go every target.
    pub(crate) fn note_times(&mut self, times: [Option<GlassTime>; 2], warnings: &mut WarningLog) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !times.iter().all(|&time| session.note_frame(time, warnings)) {
            self.session = None;
            self.turn_off();
        }
    }

    /// Plans `scene`'s glass for a frame of `facts` drawn at `now`, notes the plan's warnings, and
    /// makes what the frame lacks: the pipelines, and the target of each layer that is blurred. The
    /// frame then ends with [`GlassPass::frame_committed`] or [`GlassPass::frame_failed`].
    pub(crate) fn begin(
        &mut self,
        device: &Device,
        scene: &Scene,
        facts: FrameFacts,
        now: Instant,
        warnings: &mut WarningLog,
    ) -> Result<(), RenderError> {
        if self.session.is_some() && has_ended() {
            // Another window's backend ended the session's glass.
            self.session = None;
            self.turn_off();
        }
        self.retire_idle(now);
        self.running = self.on && (self.plan.is_some() || !scene.glass.is_empty());
        if !self.running {
            return Ok(());
        }
        let surfaces = MarkedSurfaces::of(scene);
        if surfaces.turned_since(self.surfaces) {
            self.retire_all();
        }
        self.surfaces = surfaces;
        let plan = self.plan.get_or_insert_with(|| Box::new(GlassPlan::new()));
        #[cfg(test)]
        {
            plan.whole_pages = self.whole_pages;
        }
        plan.make(scene, facts, &mut self.keys);
        plan.note_warnings(warnings);
        for i in 0..MAX_GLASS_LAYERS {
            let Some(layer) = self.plan.as_ref().and_then(|plan| plan.layers().get(i)) else {
                break;
            };
            if !layer.is_live() {
                continue;
            }
            let (need, light_blur) = (layer.target(), layer.has_light_blur());
            debug_assert!(
                !layer.reused()
                    || self.targets[i]
                        .as_ref()
                        .is_some_and(|t| t.holds(need) && (!light_blur || t.rung(1).is_some())),
                "a kept key's target holds its layer, with the light blur it reads"
            );
            if self
                .prepare_layer(device, i, (need, light_blur), now)
                .is_err()
            {
                warnings.note(WARN_GLASS_PASS_FAILED);
                self.turn_off();
                return Ok(());
            }
        }
        if self.prepare_page(device, now).is_err() {
            warnings.note(WARN_GLASS_PASS_FAILED);
            self.turn_off();
        }
        Ok(())
    }

    /// Makes what layer `i` lacks: the pipelines, a target of at least `need` half-size texels, and rung
    /// 1's texture where `light_blur` says a surface reads it. A target it replaces goes to the retired
    /// textures, on an error too.
    fn prepare_layer(
        &mut self,
        device: &Device,
        i: usize,
        (need, light_blur): (Size, bool),
        now: Instant,
    ) -> Result<(), RenderError> {
        if self.pipelines.is_none() {
            self.pipelines = Some(GlassPipelines::new(device, self.format)?);
        }
        let target = match self.targets[i].take() {
            Some(target) if target.holds(need) => target,
            held => {
                let fresh = self.new_target(device, need, held.as_ref(), now);
                self.retired
                    .extend(held.iter().flat_map(LayerTarget::textures).cloned());
                fresh?
            }
        };
        let target = self.targets[i].insert(target);
        target.note_use(need, now);
        if light_blur {
            target.need_light_blur(device, now)?;
        }
        Ok(())
    }

    /// Makes the page the frame's backdrops are drawn on, where one is and the page held is too small. The
    /// one it replaces goes to the retired textures, on an error too.
    fn prepare_page(&mut self, device: &Device, now: Instant) -> Result<(), RenderError> {
        let need = self.plan.as_ref().map(|plan| plan.page_target());
        let Some(need) = need.filter(|need| need.w > 0 && need.h > 0) else {
            return Ok(());
        };
        let page = match self.page.take() {
            Some(page) if page.holds(need) => page,
            held => {
                let fresh = self.new_page(device, need, held.as_ref(), now);
                self.retired.extend(held.map(|page| page.texture().clone()));
                fresh?
            }
        };
        self.page.insert(page).note_use(need, now);
        Ok(())
    }

    fn new_page(
        &mut self,
        device: &Device,
        need: Size,
        held: Option<&PageTarget>,
        now: Instant,
    ) -> Result<PageTarget, RenderError> {
        #[cfg(test)]
        if std::mem::take(&mut self.fail_next_page) {
            return Err(RenderError::Device(super::METAL_ALLOCATION_FAILED));
        }
        PageTarget::new(device, need, held, now)
    }

    fn new_target(
        &mut self,
        device: &Device,
        need: Size,
        held: Option<&LayerTarget>,
        now: Instant,
    ) -> Result<LayerTarget, RenderError> {
        #[cfg(test)]
        if std::mem::take(&mut self.fail_next_target) {
            return Err(RenderError::Device(super::METAL_ALLOCATION_FAILED));
        }
        LayerTarget::new(device, need, held, now)
    }

    /// The pass goes off for the renderer's life: what it held is zeroed by the frame being drawn, or
    /// the next one, and let go, and every surface is drawn as its fallback from that frame on.
    fn turn_off(&mut self) {
        self.ended = true;
        self.on = false;
        self.running = false;
        self.retire_all();
        self.pipelines = None;
        self.plan = None;
    }

    /// How the frame's surfaces are drawn.
    pub(crate) fn form(&self) -> GlassForm<'_> {
        match &self.plan {
            Some(plan) if self.running => GlassForm::Pass(plan),
            _ => GlassForm::Fallback,
        }
    }

    /// Whether the frame draws and blurs a backdrop.
    pub(crate) fn has_backdrops(&self) -> bool {
        self.running && self.plan.as_ref().is_some_and(|plan| plan.has_steps())
    }

    /// Encodes the frame's backdrops and their blurs into `command_buffer`, from the instances of
    /// `frame`, each page cleared to the frame's colour first. Only a frame that
    /// [`GlassPass::has_backdrops`] has any, and [`GlassPass::begin`] made what they are drawn with, so
    /// without a plan, its pipelines or its page the frame is refused.
    pub(crate) fn encode_backdrops(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        frame: &EncodeFrame<'_>,
        clear: crate::color::Rgba,
    ) -> Result<(), RenderError> {
        let (Some(plan), Some(pipelines), Some(page)) = (&self.plan, &self.pipelines, &self.page)
        else {
            return Err(passes::BAD_STEP);
        };
        passes::encode(
            command_buffer,
            &passes::Inputs {
                plan,
                pipelines,
                targets: &self.targets,
                page,
                frame,
                clear,
                #[cfg(test)]
                over_whole_page: self.over_whole_page,
            },
        )
    }

    /// Encodes the zeroing of the textures this frame let go into `command_buffer`, the frame's own:
    /// nothing in the frame reads them.
    pub(crate) fn encode_retired(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        self.retired
            .iter()
            .try_for_each(|texture| encode_clear(command_buffer, texture))
    }

    /// The frame was committed: its keys hold, and the targets it let go are dropped (the command
    /// buffer retains them until it has zeroed them).
    pub(crate) fn frame_committed(&mut self) {
        self.keys.commit();
        self.retired.clear();
    }

    /// Forgets every backdrop's key, keeping the targets: the next frame blurs each again.
    pub(crate) fn forget_backdrops(&mut self) {
        self.keys.clear();
    }

    /// The frame was planned and not committed: no target is known to hold its key's blur.
    pub(crate) fn frame_failed(&mut self) {
        self.keys.frame_failed();
    }

    /// What the main pass draws layer `layer`'s surfaces with; `None` when the frame has no such layer.
    pub(crate) fn surface_draw(&self, layer: usize) -> Option<SurfaceDraw<'_>> {
        let target = self.targets.get(layer)?.as_ref()?;
        let pipelines = self.pipelines.as_ref()?;
        Some(SurfaceDraw {
            pipeline: pipelines.surface(),
            backdrop: target.level(0),
            size: target.size(),
            light_blur: target.light_blur(),
            wide_blurs: target.wide_blurs(),
            sampler: pipelines.sampler(),
        })
    }

    /// Lets every target, every light blur and the page go that no frame has used for [`TARGET_IDLE`]. The
    /// keys go with a target, so what is glass is blurred once more; a kept key's surfaces read no light
    /// blur that is idle, and none reads the page.
    fn retire_idle(&mut self, now: Instant) {
        let idle = |filled: Instant| now.duration_since(filled) > TARGET_IDLE;
        let mut released = false;
        for slot in &mut self.targets {
            if let Some(target) = slot.take_if(|target| idle(target.last_filled())) {
                self.retired.extend(target.textures().cloned());
                released = true;
            }
        }
        if released {
            self.keys.clear();
        }
        for target in self.targets.iter_mut().flatten() {
            self.retired.extend(target.take_light_blur(idle));
        }
        let page = self.page.take_if(|page| idle(page.last_filled()));
        self.retired.extend(page.map(|page| page.texture().clone()));
    }

    /// Lets every texture go and forgets every backdrop: the next frame draws and blurs each again.
    pub(crate) fn retire_all(&mut self) {
        self.keys.clear();
        let held: Vec<Texture> = self.held().cloned().collect();
        self.retired.extend(held);
        self.targets = [const { None }; MAX_GLASS_LAYERS];
        self.page = None;
    }

    /// Every texture in use: the layers' and the page.
    fn held(&self) -> impl Iterator<Item = &Texture> {
        let layers = self.targets.iter().flatten();
        layers
            .flat_map(LayerTarget::textures)
            .chain(self.page.iter().map(PageTarget::texture))
    }

    /// Whether any texture exists.
    pub(crate) fn has_targets(&self) -> bool {
        !self.retired.is_empty() || self.held().next().is_some()
    }

    /// Drops the targets that were let go, once the command buffer that zeroes them is committed.
    pub(crate) fn drop_retired(&mut self) {
        self.retired.clear();
    }

    /// Encodes the zeroing of every target, for the renderer's drop.
    pub(crate) fn encode_release(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        self.held()
            .chain(&self.retired)
            .try_for_each(|texture| encode_clear(command_buffer, texture))
    }

    /// Keeps every texture alive for good, for a GPU that may still use them: one more reference to each
    /// that is never released.
    pub(crate) fn leak_textures(&self) {
        let mut count = 0;
        for texture in self.held().chain(&self.retired) {
            std::mem::forget(texture.clone());
            count += 1;
        }
        leak::note(count);
    }
}

#[cfg(test)]
impl GlassPass {
    /// The targets, by layer.
    pub(crate) fn targets(&self) -> &[Option<LayerTarget>; MAX_GLASS_LAYERS] {
        &self.targets
    }

    /// The textures of every target by layer and level, then the page, held.
    pub(crate) fn textures(&self) -> Vec<Texture> {
        self.held().cloned().collect()
    }

    /// Whether it holds a page.
    pub(crate) fn has_page(&self) -> bool {
        self.page.is_some()
    }

    /// The plan of the last frame.
    pub(crate) fn plan(&self) -> Option<&GlassPlan> {
        self.plan.as_deref()
    }

    /// Makes every target `by` older.
    pub(crate) fn age(&mut self, by: Duration) {
        self.targets
            .iter_mut()
            .flatten()
            .for_each(|target| target.age(by));
        self.page.iter_mut().for_each(|page| page.age(by));
    }
}
