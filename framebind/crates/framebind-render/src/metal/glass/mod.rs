//! The glass pass on Metal. It carries out the steps of the glass plan (`draw_plan/glass/mod.rs`)
//! in a command buffer that is committed before the drawable's. What lies under each surface is
//! drawn on a page, shrunk to half size into the layer's target and blurred there. The main pass
//! then draws the surface from that target. A layer whose backdrop did not change has no steps.
//!
//! - The targets (`targets.rs`) are kept from frame to frame. They hold drawn pixels, so each is
//!   zeroed on the GPU before it is freed: when a larger one replaces it, after [`TARGET_IDLE`]
//!   without use, at a purge and in the renderer's drop.
//! - When a surface may have turned to its fallback, because a secret is under it now, every target
//!   is let go and made again, so nothing it showed stays.
//! - The pipelines are made for the first frame with glass, on the render thread.
//! - When Metal makes no pipeline or target, the pass is off for the renderer's life, with one
//!   `GlassPassFailed` warning, and every surface draws its fallback.
//! - A backend that presents also has the session's limits ([`GlassPass::limit`]). A GPU below the
//!   floor, or a pass over its budget, turns the glass off in every backend. The off-screen
//!   renderer has no limits, so its pictures do not depend on the machine's speed.

mod passes;
mod pipelines;
mod targets;

#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLCommandBuffer, MTLDevice, MTLGPUFamily, MTLPixelFormat, MTLSamplerState, MTLTexture,
};

use super::device::{Device, apple_family};
use super::encode::EncodeFrame;
use super::pipelines::PipelineState;
use crate::backend::RenderError;
use crate::damage::FrameFacts;
use crate::draw_plan::GlassForm;
#[cfg(test)]
pub(crate) use crate::draw_plan::glass::GLASS_TARGET_IDLE_NS;
pub(crate) use crate::draw_plan::glass::WARN_GLASS_PASS_FAILED;
use crate::draw_plan::glass::{
    BackdropKeys, GlassPlan, MAX_GLASS_LAYERS, MarkedSurfaces, TARGET_IDLE,
};
use crate::geometry::Size;
use crate::glass::GlassTime;
use crate::glass::session::{GlassSession, MetalFamilies, has_ended};
use crate::picture_plan::PictureStamps;
use crate::scene::Scene;
use crate::warnings::WarningLog;

#[cfg(test)]
pub(crate) use self::passes::BlurPass;
pub(crate) use self::pipelines::GlassPipelines;
#[cfg(test)]
pub(crate) use self::pipelines::{BACKDROP_MSL, GLASS_MSL};
pub(crate) use self::targets::LayerTarget;
use self::targets::{PageTarget, Texture};

pub(crate) struct SurfaceDraw<'a> {
    pub(crate) pipeline: &'a PipelineState,
    /// The layer's half-size backdrops.
    pub(crate) backdrop: &'a ProtocolObject<dyn MTLTexture>,
    /// The size of `backdrop` in texels.
    pub(crate) size: Size,
    /// The same size as `backdrop`. In `wide_blurs` each rung is a mip level.
    pub(crate) light_blur: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) wide_blurs: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) sampler: &'a ProtocolObject<dyn MTLSamplerState>,
}

pub(crate) struct GlassPass {
    /// The main pass's pixel format.
    format: MTLPixelFormat,
    /// While off, every surface is drawn as its fallback quad.
    on: bool,
    /// Made for the first frame with glass, as the plan is.
    pipelines: Option<GlassPipelines>,
    plan: Option<Box<GlassPlan>>,
    keys: BackdropKeys,
    targets: [Option<LayerTarget>; MAX_GLASS_LAYERS],
    page: Option<PageTarget>,
    /// Textures no later frame uses, until the renderer takes them.
    retired: Vec<Texture>,
    /// The last frame's surfaces, those over a secret counted apart.
    surfaces: MarkedSurfaces,
    /// The frame being drawn runs the pass.
    running: bool,
    /// The pass is off for the renderer's life.
    ended: bool,
    /// `None` where the renderer has no limits.
    session: Option<GlassSession>,
    /// The next target fails as Metal's would.
    #[cfg(test)]
    pub(crate) fail_next_target: bool,
    /// The next page fails as Metal's would.
    #[cfg(test)]
    pub(crate) fail_next_page: bool,
    /// Every page is drawn whole, and each pass covers the whole texture. The strips and the
    /// constrained pass are timed against these.
    #[cfg(test)]
    pub(crate) whole_pages: bool,
    #[cfg(test)]
    pub(crate) over_whole_page: bool,
}

impl GlassPass {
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

    /// While off, the targets go once they are idle.
    pub(crate) fn set_on(&mut self, on: bool) {
        self.on = on && !self.ended;
        // The keys would miss the atlas uploads of the frames in between.
        self.keys.clear();
    }

    pub(crate) fn limit_on(&mut self, device: &Device, warnings: &mut WarningLog) {
        let families = MetalFamilies {
            apple: apple_family(device),
            mac2: device.supportsFamily(MTLGPUFamily::Mac2),
        };
        self.limit(families, warnings);
    }

    /// Holds the pass to the session's limits. It is off at once on a GPU below the floor and in a
    /// session whose glass has ended.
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

    /// Counts the times against the budget. The one that passes it turns the pass off before the
    /// next frame is planned.
    pub(crate) fn note_times(&mut self, times: [Option<GlassTime>; 2], warnings: &mut WarningLog) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !times.iter().all(|&time| session.note_frame(time, warnings)) {
            self.session = None;
            self.turn_off();
        }
    }

    /// Plans `scene`'s glass and makes the pipelines and targets the frame lacks. `pictures` says
    /// what the slots hold once the frame's uploads are encoded. The frame ends with
    /// [`GlassPass::frame_committed`] or [`GlassPass::frame_failed`].
    pub(crate) fn begin(
        &mut self,
        device: &Device,
        (scene, pictures): (&Scene, impl FnOnce() -> PictureStamps),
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
        let plan = self.plan.get_or_insert_with(|| Box::new(GlassPlan::new()));
        #[cfg(test)]
        {
            plan.whole_pages = self.whole_pages;
        }
        let pictures = pictures();
        plan.make((scene, &pictures), facts, &mut self.keys);
        plan.note_warnings(warnings);
        let surfaces = MarkedSurfaces::of(scene, plan);
        if surfaces.turned_since(self.surfaces) {
            self.retire_all();
            // The plan was made with the keys of the targets that just went.
            if let Some(plan) = self.plan.as_mut() {
                plan.make((scene, &pictures), facts, &mut self.keys);
            }
        }
        self.surfaces = surfaces;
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

    /// Makes what layer `i` lacks. A target that is replaced is retired, on an error too.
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

    /// Makes the page if the frame needs a larger one. The replaced one is retired, on an error
    /// too.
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

    /// Turns the pass off for the renderer's life and retires what it held.
    fn turn_off(&mut self) {
        self.ended = true;
        self.on = false;
        self.running = false;
        self.retire_all();
        self.pipelines = None;
        self.plan = None;
    }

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

    /// Encodes the backdrops and their blurs. Refused when [`GlassPass::begin`] left no plan,
    /// pipelines or page.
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

    /// The textures no later frame uses, for the caller to zero and then free.
    pub(crate) fn retired(&mut self) -> &mut Vec<Texture> {
        &mut self.retired
    }

    pub(crate) fn frame_committed(&mut self) {
        self.keys.commit();
    }

    /// Forgets every backdrop's key and keeps the targets, so the next frame blurs each again.
    pub(crate) fn forget_backdrops(&mut self) {
        self.keys.clear();
    }

    /// The frame was not committed, so no target is known to hold its key's blur.
    pub(crate) fn frame_failed(&mut self) {
        self.keys.frame_failed();
    }

    /// `None` when the frame has no such layer.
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

    /// Retires every target, light blur and page that was not used for [`TARGET_IDLE`]. The keys go
    /// only with a target: a surface whose key is kept reads neither the page nor an idle light
    /// blur.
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

    /// Retires every texture and forgets every backdrop.
    pub(crate) fn retire_all(&mut self) {
        self.keys.clear();
        let held: Vec<Texture> = self.held().cloned().collect();
        self.retired.extend(held);
        self.targets = [const { None }; MAX_GLASS_LAYERS];
        self.page = None;
    }

    fn held(&self) -> impl Iterator<Item = &Texture> {
        let layers = self.targets.iter().flatten();
        layers
            .flat_map(LayerTarget::textures)
            .chain(self.page.iter().map(PageTarget::texture))
    }

    pub(crate) fn has_targets(&self) -> bool {
        !self.retired.is_empty() || self.held().next().is_some()
    }

    pub(crate) fn all_textures(&self) -> impl Iterator<Item = &Texture> {
        self.held().chain(&self.retired)
    }
}

#[cfg(test)]
impl GlassPass {
    pub(crate) fn targets(&self) -> &[Option<LayerTarget>; MAX_GLASS_LAYERS] {
        &self.targets
    }

    pub(crate) fn textures(&self) -> Vec<Texture> {
        self.held().cloned().collect()
    }

    pub(crate) fn has_page(&self) -> bool {
        self.page.is_some()
    }

    pub(crate) fn plan(&self) -> Option<&GlassPlan> {
        self.plan.as_deref()
    }

    pub(crate) fn age(&mut self, by: Duration) {
        self.targets
            .iter_mut()
            .flatten()
            .for_each(|target| target.age(by));
        self.page.iter_mut().for_each(|page| page.age(by));
    }
}
