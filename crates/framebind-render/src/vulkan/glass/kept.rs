//! The images the glass pass holds, and how they are freed.
//!
//! An image that is no longer needed is retired. The current frame zeroes it, after every earlier
//! frame has read it, and it is freed after that frame's fence. A purge and the backend's drop zero
//! and free everything at once on an idle device ([`Kept::record_release`]).
//!
//! Afterwards every read of the image gives 0. That does not prove that the memory is zero: a
//! driver may only note the clear in its compression data, and Vulkan has no call that rules this
//! out for an image. After a lost device nothing can be zeroed.

use std::time::Instant;

use ash::vk;

use super::image::GlassImage;
use super::passes::{RenderPasses, record_zeroes};
use super::targets::{LayerTarget, LetGo, Maker, PageTarget};
use crate::backend::RenderError;
use crate::draw_plan::glass::{MAX_GLASS_LAYERS, TARGET_IDLE};
use crate::frame::FRAMES_IN_FLIGHT;
use crate::geometry::Size;

pub(super) struct Kept {
    pub(super) targets: [Option<LayerTarget>; MAX_GLASS_LAYERS],
    pub(super) page: Option<PageTarget>,
    /// Let go by the current frame, which zeroes them.
    retired: Vec<LetGo>,
    /// For each slot, what its last frame zeroed. Freed after its fence.
    waiting: [Vec<LetGo>; FRAMES_IN_FLIGHT as usize],
}

/// Boxed, since the other variants are small.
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

    /// Makes what layer `i` lacks: a target for `need` half-size texels, and with `light_blur` the
    /// image of rung 1. A target that is replaced is retired, also when this fails.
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
                // SAFETY: this function's contract.
                unsafe { LayerTarget::new(maker, need, replaced, now) }?
            }
        };
        let target = self.targets[i].insert(target);
        target.note_use(need, now);
        if light_blur {
            // SAFETY: this function's contract.
            unsafe { target.need_light_blur(maker, now) }?;
        }
        Ok(())
    }

    /// Makes the page for `need` pixels when the current one is too small. That one is retired,
    /// also when this fails.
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
                // SAFETY: this function's contract.
                unsafe { PageTarget::new(maker, need, replaced, now) }?
            }
        };
        self.page.insert(page).note_use(need, now);
        Ok(())
    }

    /// Retires what no frame has used for [`TARGET_IDLE`]. Returns whether a target went, since the
    /// caller must then forget the backdrops' keys. No key depends on the page or on an idle light
    /// blur.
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

    pub(super) fn retire_all(&mut self) {
        for slot in &mut self.targets {
            self.retired.extend(slot.take().map(layer));
        }
        self.retired.extend(self.page.take().map(LetGo::Page));
    }

    /// Zeroes the new images before their first read, and those the frame let go, which then wait
    /// for its fence. If the frame is not submitted, the backend's drop zeroes them again.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass on the images' device, for a frame of slot `slot`,
    /// for which [`Kept::settle`] ran. Every earlier read of a retired image was submitted.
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
            // SAFETY: this function's contract.
            unsafe { record_zeroes(d, cmd, passes, image) };
        }
        self.waiting[slot].append(&mut self.retired);
    }

    /// Frees what the last frame of slot `slot` zeroed.
    ///
    /// # Safety
    /// `d` made the images, and the slot's fence was waited on after that frame was submitted.
    pub(super) unsafe fn settle(&mut self, d: &ash::Device, slot: usize) {
        for held in self.waiting[slot].drain(..) {
            // SAFETY: the last frame that used it has completed (caller).
            unsafe { held.destroy(d) };
        }
    }

    pub(super) fn has_images(&self) -> bool {
        self.in_use().next().is_some()
            || !self.retired.is_empty()
            || self.waiting.iter().any(|waiting| !waiting.is_empty())
    }

    /// Zeroes every image. This includes those that wait for a fence, since their frame may not
    /// have been submitted.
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
            // SAFETY: this function's contract.
            unsafe { record_zeroes(d, cmd, passes, image) };
        }
    }

    /// Frees every image.
    ///
    /// # Safety
    /// `d` made them, and no submission that uses one is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        self.retire_all();
        let waiting = self
            .waiting
            .iter_mut()
            .flat_map(|waiting| waiting.drain(..));
        for held in self.retired.drain(..).chain(waiting) {
            // SAFETY: this function's contract.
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
    /// How many images wait for a fence, by frame slot.
    pub(super) fn waiting(&self) -> [usize; FRAMES_IN_FLIGHT as usize] {
        [0, 1].map(|slot: usize| self.waiting[slot].iter().flat_map(LetGo::images).count())
    }

    /// The images in use: those of each layer by level, its light blur, then the page.
    pub(super) fn images(&self) -> Vec<&GlassImage> {
        self.in_use().collect()
    }

    /// The images that were retired or wait for a fence.
    pub(super) fn going(&self) -> Vec<&GlassImage> {
        let waiting = self.waiting.iter().flatten();
        let going = self.retired.iter().chain(waiting);
        going.flat_map(LetGo::images).collect()
    }
}
