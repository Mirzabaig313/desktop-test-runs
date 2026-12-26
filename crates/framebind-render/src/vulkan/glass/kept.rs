//! The images the glass pass holds, and how each goes: zeroed by the GPU, then freed once no frame can
//! read it.
//!
//! An image that goes is *retired* by the frame being recorded, whatever the reason: a larger one takes its
//! place, no frame has used it for a while, or a surface that showed it may stand over a secret now. That
//! frame's commands zero it, after every earlier frame has read it (`passes.rs`, "Order"), and it then
//! *waits* for the frame's fence, after which its memory goes. A purge and the backend's drop zero and free
//! everything at once, on an idle device ([`Kept::record_release`]).
//!
//! **What zeroed means.** Every texel reads as 0 afterwards, by any use of the image. The bytes of the
//! memory may be another matter: a driver may carry out a clear of a whole image as a note in its
//! compression data and leave the old bytes behind, for whoever gets the memory next (D-SEC-11 names the
//! driver whose source says so). Vulkan has no call that rules it out for an image. After a lost device, and
//! when the drop's own clear fails, nothing is zeroed: the first frees the images as they are, the second
//! keeps them in the process.

use std::time::Instant;

use ash::vk;

use super::image::GlassImage;
use super::passes::{RenderPasses, record_zeroes};
use super::targets::{LayerTarget, LetGo, Maker, PageTarget};
use crate::backend::RenderError;
use crate::draw_plan::glass::{MAX_GLASS_LAYERS, TARGET_IDLE};
use crate::frame::FRAMES_IN_FLIGHT;
use crate::geometry::Size;

/// Every image of the pass. See the module doc.
pub(super) struct Kept {
    pub(super) targets: [Option<LayerTarget>; MAX_GLASS_LAYERS],
    /// The page the backdrops are drawn on.
    pub(super) page: Option<PageTarget>,
    /// What the frame being recorded let go, to be zeroed by it.
    retired: Vec<LetGo>,
    /// For each frame slot, what its last frame zeroed: freed once that frame's fence was waited on.
    waiting: [Vec<LetGo>; FRAMES_IN_FLIGHT as usize],
}

/// A layer's images as they go. It is boxed: a layer goes rarely, and the lists hold small things too.
fn layer(target: LayerTarget) -> LetGo {
    LetGo::Layer(Box::new(target))
}

impl Kept {
    pub(super) fn new() -> Kept {
        Kept {
            targets: [const { None }; MAX_GLASS_LAYERS],
            page: None,
            retired: Vec::new(),
            waiting: [const { Vec::new() }; FRAMES_IN_FLIGHT as usize],
        }
    }

    /// Makes what layer `i` lacks: a target of at least `need` half-size texels, and rung 1's image where
    /// `light_blur` says a surface reads it. A target it replaces is retired, on an error too.
    ///
    /// # Safety
    /// `maker`'s device is valid.
    pub(super) unsafe fn prepare_layer(
        &mut self,
        maker: Maker<'_>,
        i: usize,
        (need, light_blur): (Size, bool),
        now: Instant,
    ) -> Result<(), RenderError> {
        let target = match self.targets[i].take() {
            Some(target) if target.holds(need) => target,
            held => {
                let replaced = held.as_ref().map(LayerTarget::size);
                self.retired.extend(held.map(layer));
                // SAFETY: the caller's duty.
                unsafe { LayerTarget::new(maker, need, replaced, now) }?
            }
        };
        let target = self.targets[i].insert(target);
        target.note_use(need, now);
        if light_blur {
            // SAFETY: the caller's duty.
            unsafe { target.need_light_blur(maker, now) }?;
        }
        Ok(())
    }

    /// Makes the page for `need` px, where one is needed and the page held is too small. The one it replaces
    /// is retired, on an error too.
    ///
    /// # Safety
    /// `maker`'s device is valid.
    pub(super) unsafe fn prepare_page(
        &mut self,
        maker: Maker<'_>,
        need: Size,
        now: Instant,
    ) -> Result<(), RenderError> {
        if need.w == 0 || need.h == 0 {
            return Ok(());
        }
        let page = match self.page.take() {
            Some(page) if page.holds(need) => page,
            held => {
                let replaced = held.as_ref().map(PageTarget::size);
                self.retired.extend(held.map(LetGo::Page));
                // SAFETY: the caller's duty.
                unsafe { PageTarget::new(maker, need, replaced, now) }?
            }
        };
        self.page.insert(page).note_use(need, now);
        Ok(())
    }

    /// Retires every target, every light blur and the page that no frame has used for [`TARGET_IDLE`]. True
    /// when a target went: the backdrop keys go with it, so what is glass is blurred once more. A kept key's
    /// surfaces read no light blur that is idle, and none reads the page.
    pub(super) fn retire_idle(&mut self, now: Instant) -> bool {
        let idle = |used: Instant| now.duration_since(used) > TARGET_IDLE;
        let mut released = false;
        for slot in &mut self.targets {
            let gone = slot.take_if(|target| idle(target.last_filled()));
            released |= gone.is_some();
            self.retired.extend(gone.map(layer));
        }
        for target in self.targets.iter_mut().flatten() {
            let light = target.take_light_blur(idle);
            self.retired.extend(light.map(LetGo::Light));
        }
        let page = self.page.take_if(|page| idle(page.last_filled()));
        self.retired.extend(page.map(LetGo::Page));
        released
    }

    /// Retires everything.
    pub(super) fn retire_all(&mut self) {
        for slot in &mut self.targets {
            self.retired.extend(slot.take().map(layer));
        }
        self.retired.extend(self.page.take().map(LetGo::Page));
    }

    /// Records, for the frame of slot `slot`, the zeroing of every image that is new, before anything reads
    /// it, and of every one the frame let go, which then waits for the frame's fence. A frame that is not
    /// submitted is the backend's last (`flow/mod.rs`), and the backend's drop zeroes every image again.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass on the images' device, for a frame of slot `slot` whose
    /// fence was waited on ([`Kept::settle`]). Every earlier read of a retired image was submitted before.
    pub(super) unsafe fn record_zeroes(
        &mut self,
        d: &ash::Device,
        cmd: vk::CommandBuffer,
        passes: &RenderPasses,
        slot: usize,
    ) {
        let new = self.in_use().filter(|image| image.take_fresh());
        let gone = self.retired.iter().flat_map(LetGo::images);
        for image in new.chain(gone) {
            // SAFETY: the caller's duties.
            unsafe { record_zeroes(d, cmd, passes, image) };
        }
        self.waiting[slot].append(&mut self.retired);
    }

    /// Frees what the last frame of slot `slot` zeroed.
    ///
    /// # Safety
    /// `d` made the images, and the slot's fence was waited on since that frame was submitted.
    pub(super) unsafe fn settle(&mut self, d: &ash::Device, slot: usize) {
        for held in self.waiting[slot].drain(..) {
            // SAFETY: the frame that let it go was the last to refer to it, and has completed (caller).
            unsafe { held.destroy(d) };
        }
    }

    /// Whether any image exists.
    pub(super) fn has_images(&self) -> bool {
        self.in_use().next().is_some()
            || !self.retired.is_empty()
            || self.waiting.iter().any(|waiting| !waiting.is_empty())
    }

    /// Records the zeroing of every image, those that wait for a fence too: their frame may never have been
    /// submitted.
    ///
    /// # Safety
    /// As [`Kept::record_zeroes`], on an idle device.
    pub(super) unsafe fn record_release(
        &self,
        d: &ash::Device,
        cmd: vk::CommandBuffer,
        passes: &RenderPasses,
    ) {
        let going = self.retired.iter().chain(self.waiting.iter().flatten());
        for image in self.in_use().chain(going.flat_map(LetGo::images)) {
            // SAFETY: the caller's duties.
            unsafe { record_zeroes(d, cmd, passes, image) };
        }
    }

    /// Frees every image.
    ///
    /// # Safety
    /// `d` made them, and no submission that refers to one is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        self.retire_all();
        let waiting = self
            .waiting
            .iter_mut()
            .flat_map(|waiting| waiting.drain(..));
        for held in self.retired.drain(..).chain(waiting) {
            // SAFETY: the caller's duty.
            unsafe { held.destroy(d) };
        }
    }

    /// The images a frame may read or draw on.
    fn in_use(&self) -> impl Iterator<Item = &GlassImage> {
        let layers = self.targets.iter().flatten().flat_map(LayerTarget::images);
        layers.chain(self.page.iter().map(PageTarget::image))
    }
}

#[cfg(all(test, target_os = "linux"))]
impl Kept {
    /// What waits for a fence, by frame slot.
    pub(super) fn waiting(&self) -> [usize; FRAMES_IN_FLIGHT as usize] {
        [0, 1].map(|slot: usize| self.waiting[slot].iter().flat_map(LetGo::images).count())
    }

    /// The images in use: each layer's by level, with its light blur after them, then the page.
    pub(super) fn images(&self) -> Vec<&GlassImage> {
        self.in_use().collect()
    }

    /// The images that go: retired, or waiting for a fence.
    pub(super) fn going(&self) -> Vec<&GlassImage> {
        let waiting = self.waiting.iter().flatten();
        let going = self.retired.iter().chain(waiting);
        going.flat_map(LetGo::images).collect()
    }
}
