//! The glass pass on Metal. A frame with a surface the glass plan (`draw_plan/glass/mod.rs`) gives a
//! backdrop runs, in a command buffer of its own that is committed before the drawable's, the plan's
//! steps: what lies under each surface drawn again at half size into its layer's target, and the blur
//! over it (`passes.rs`). The main pass then draws each surface with the glass pipeline, which reads
//! the target. A layer whose backdrop is the last frame's has no step, and a frame with no step has
//! no such command buffer.
//!
//! **The targets** (`targets.rs`) are made for the first frame that fills them, one for each glass
//! layer, and kept: a frame after it makes none. They hold drawn pixels, so each is zeroed on the GPU
//! before its last reference goes: when a larger one replaces it, when no frame has filled it for
//! [`GLASS_TARGET_IDLE_NS`], at a purge, and when the renderer is dropped.
//!
//! **A surface that turns to its fallback** ([`Glass::fallback_only`](crate::scene::Glass::fallback_only),
//! which the paint walk sets over a secret) leaves nothing of what it showed: in the frame where the
//! set of those surfaces changes, every target is let go and made again for what is still glass.
//!
//! **The pipelines** are made for the first frame with glass, on the render thread: that frame took
//! 2.5 to 3.2 ms on an Apple M4 in a release build (2026-12-22; the pipelines alone 0.75 to 1.4 ms,
//! with the system's shader cache warm), under the 8 ms at which they would be made with the
//! renderer. When Metal makes no pipeline or no target, the pass is off for the renderer's life
//! (`GlassPassFailed`, noted once) and every surface draws its fallback.

mod passes;
mod pipelines;
mod targets;

use std::time::{Duration, Instant};

#[cfg(test)]
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLPixelFormat, MTLTexture};

use super::device::Device;
use super::encode::EncodeFrame;
use super::pipelines::PipelineState;
use crate::backend::RenderError;
use crate::damage::FrameFacts;
use crate::draw_plan::GlassForm;
use crate::draw_plan::glass::{BackdropKeys, GlassPlan, MAX_GLASS_LAYERS};
use crate::geometry::Size;
#[cfg(test)]
use crate::glass::MAX_BLUR_LEVELS;
use crate::hash::fnv1a_64;
use crate::scene::Scene;
use crate::warnings::WarningLog;

#[cfg(test)]
pub(crate) use self::passes::BlurPass;
pub(crate) use self::pipelines::GlassPipelines;
#[cfg(test)]
pub(crate) use self::pipelines::{BACKDROP_MSL, GLASS_MSL};
pub(crate) use self::targets::LayerTarget;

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
    /// The layer's target, its blurred backdrops at level 0.
    pub(crate) backdrop: &'a ProtocolObject<dyn MTLTexture>,
    /// That texture's size in texels.
    pub(crate) size: Size,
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
    /// Targets no later frame uses, to be zeroed by the frame being drawn and dropped once it is
    /// committed.
    retired: Vec<LayerTarget>,
    /// Which surfaces of the last frame draw their fallback only ([`fallback_set`]).
    fallbacks: u64,
    /// The frame being drawn runs the pass.
    running: bool,
    /// Metal failed to make a pipeline or a target: the pass stays off.
    failed: bool,
    /// Tests: the next target to be made fails as Metal's would.
    #[cfg(test)]
    pub(crate) fail_next_target: bool,
}

/// Which surfaces of `scene` draw their fallback only, as one number: 0 for none. It is the hash of
/// their places in the scene's glass list, so a surface that turns to its fallback changes it.
fn fallback_set(scene: &Scene) -> u64 {
    let marked = scene.glass.iter().enumerate();
    marked
        .filter(|(_, surface)| surface.item.fallback_only)
        .fold(0, |set, (place, _)| {
            let mut bytes = [0; 16];
            bytes[..8].copy_from_slice(&set.to_le_bytes());
            bytes[8..].copy_from_slice(&(place as u64).to_le_bytes());
            fnv1a_64(&bytes)
        })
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
            retired: Vec::new(),
            fallbacks: 0,
            running: false,
            failed: false,
            #[cfg(test)]
            fail_next_target: false,
        }
    }

    /// Turns the pass on or off for the frames that follow: off, every surface is drawn as its
    /// fallback quad, and the targets go as they do when no glass is drawn.
    pub(crate) fn set_on(&mut self, on: bool) {
        self.on = on && !self.failed;
        // The frames in between tell the keys of no atlas upload.
        self.keys.clear();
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
        self.retire_idle(now);
        self.running = self.on && (self.plan.is_some() || !scene.glass.is_empty());
        if !self.running {
            return Ok(());
        }
        let fallbacks = fallback_set(scene);
        if fallbacks != 0 && fallbacks != self.fallbacks {
            self.retire_all();
        }
        self.fallbacks = fallbacks;
        let plan = self.plan.get_or_insert_with(|| Box::new(GlassPlan::new()));
        plan.make(scene, facts, &mut self.keys);
        plan.note_warnings(warnings);
        for i in 0..MAX_GLASS_LAYERS {
            let Some(layer) = self.plan.as_ref().and_then(|plan| plan.layers().get(i)) else {
                break;
            };
            if !layer.is_live() {
                continue;
            }
            let (need, reused) = (layer.target(), layer.reused());
            if self.prepare_layer(device, i, need, reused, now).is_err() {
                self.turn_off(warnings);
                break;
            }
        }
        Ok(())
    }

    /// Makes what layer `i`, which needs `need`, lacks: the pipelines and a target that holds it.
    /// A target it replaces goes to the retired ones, on an error too.
    fn prepare_layer(
        &mut self,
        device: &Device,
        i: usize,
        need: Size,
        reused: bool,
        now: Instant,
    ) -> Result<(), RenderError> {
        if self.pipelines.is_none() {
            self.pipelines = Some(GlassPipelines::new(device, self.format)?);
        }
        let target = match self.targets[i].take() {
            Some(target) if target.holds(need) => target,
            held => {
                debug_assert!(!reused, "a kept key's target holds its layer");
                let fresh = self.new_target(device, need, held.as_ref(), now);
                self.retired.extend(held);
                fresh?
            }
        };
        self.targets[i].insert(target).note_use(need, now);
        Ok(())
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

    /// Metal made no pipeline or target: the pass goes off for the renderer's life, what it held
    /// is zeroed by this frame and let go, and the frame draws every surface as its fallback.
    fn turn_off(&mut self, warnings: &mut WarningLog) {
        warnings.note(WARN_GLASS_PASS_FAILED);
        self.failed = true;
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
    /// `frame`, each target cleared to the frame's colour first.
    pub(crate) fn encode_backdrops(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        frame: &EncodeFrame<'_>,
        clear: crate::color::Rgba,
    ) -> Result<(), RenderError> {
        let (Some(plan), Some(pipelines)) = (&self.plan, &self.pipelines) else {
            return Ok(());
        };
        passes::encode(
            command_buffer,
            &passes::Inputs {
                plan,
                pipelines,
                targets: &self.targets,
                frame,
                clear,
            },
        )
    }

    /// Encodes the zeroing of the targets this frame let go into `command_buffer`, the frame's own:
    /// nothing in the frame reads them.
    pub(crate) fn encode_retired(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        self.retired
            .iter()
            .try_for_each(|target| target.encode_clear(command_buffer))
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
        Some(SurfaceDraw {
            pipeline: self.pipelines.as_ref()?.surface(),
            backdrop: target.level(0),
            size: target.size(),
        })
    }

    /// Lets every target go that no frame has filled for [`TARGET_IDLE`]. The keys go with them, so
    /// what is glass is blurred once more.
    fn retire_idle(&mut self, now: Instant) {
        let idle = |target: &LayerTarget| now.duration_since(target.last_filled()) > TARGET_IDLE;
        let mut released = false;
        for slot in &mut self.targets {
            if let Some(target) = slot.take_if(|target| idle(target)) {
                self.retired.push(target);
                released = true;
            }
        }
        if released {
            self.keys.clear();
        }
    }

    /// Lets every target go and forgets every backdrop: the next frame draws and blurs each again.
    pub(crate) fn retire_all(&mut self) {
        self.keys.clear();
        self.retired
            .extend(self.targets.iter_mut().filter_map(Option::take));
    }

    /// Whether any target exists.
    pub(crate) fn has_targets(&self) -> bool {
        !self.retired.is_empty() || self.targets.iter().any(Option::is_some)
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
        let kept = self.targets.iter().flatten().chain(&self.retired);
        for target in kept {
            target.encode_clear(command_buffer)?;
        }
        Ok(())
    }

    /// Keeps every target alive for good, for a GPU that may still use them.
    pub(crate) fn leak_textures(&self) {
        let kept = self.targets.iter().flatten().chain(&self.retired);
        kept.for_each(LayerTarget::leak);
    }
}

#[cfg(test)]
impl GlassPass {
    /// The targets, by layer.
    pub(crate) fn targets(&self) -> &[Option<LayerTarget>; MAX_GLASS_LAYERS] {
        &self.targets
    }

    /// The textures of every target, held, by layer and level.
    pub(crate) fn textures(&self) -> Vec<Retained<ProtocolObject<dyn MTLTexture>>> {
        let targets = self.targets.iter().flatten();
        targets
            .flat_map(|target| (0..MAX_BLUR_LEVELS).map(|level| target.texture(level)))
            .collect()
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
    }
}
