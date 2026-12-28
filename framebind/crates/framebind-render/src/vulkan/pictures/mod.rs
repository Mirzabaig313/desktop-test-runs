//! The textures of the picture slots.
//!
//! Each texture has a descriptor set of its own. Both are kept after a release until the fence of
//! the frame that cleared the texture has signalled. So no pending command buffer uses a texture
//! that is destroyed or a set that is rewritten.
//!
//! A released texture is cleared to zero before its memory is freed, since the driver may hand it
//! to anyone. The pixels in staging are wiped at the slot's next use, as glyph pixels are.

use ash::vk;

use super::vk_err;
use crate::backend::{
    MAX_PICTURE_TEXTURES, PictureUpload, RenderError, SlotSet, TextureSlot, TextureUpload,
};
use crate::draw_plan::PlannedFrame;
pub(crate) use crate::picture_plan::WARN_PICTURE_CREATE_FAILED;
pub(super) use crate::picture_plan::{PictureCopies, picture_copies};
use crate::picture_plan::{PictureRecord, PictureStamps, drop_releases};
use crate::shaders::PictureForm;
use crate::staging::Staging;
use crate::upload_plan::UploadPlan;

mod backend;
mod gpu;
mod pipelines;

pub(super) use self::gpu::SlotTexture;
pub(super) use self::pipelines::{PicturePipelines, PictureVariant};

/// The most released textures that wait for a fence. With two frames in flight a slot can wait here
/// twice, so the list can fill up. A release then waits for the oldest entry's frame.
pub(super) const MAX_DEFERRED_PICTURES: usize = MAX_PICTURE_TEXTURES as usize;

/// One for each slot and one for each waiting texture.
pub(super) const PICTURE_DESCRIPTOR_SETS: u32 = 2 * MAX_PICTURE_TEXTURES;

/// The device calls of [`PictureSlots`].
pub(super) trait PictureGpu {
    /// An image with its memory and view.
    type Texture;

    /// Makes a texture and lets `set` name it.
    ///
    /// # Safety
    /// No pending command buffer binds `set`.
    unsafe fn create(
        &mut self,
        size: [u32; 2],
        format: vk::Format,
        set: vk::DescriptorSet,
    ) -> Result<Self::Texture, vk::Result>;
    /// Records the copy of the pixels at `offset` of the staging buffer. The texture can be sampled
    /// afterwards.
    ///
    /// # Safety
    /// `texture` was just made, the command buffer is outside a render pass, and the staging buffer
    /// holds the pixels at `offset`.
    unsafe fn record_copy(&mut self, texture: &Self::Texture, size: [u32; 2], offset: u64);
    /// Records a clear of `texture` to zero, after every earlier read of it.
    ///
    /// # Safety
    /// The command buffer is outside a render pass, and `texture` is destroyed only after the
    /// frame's fence.
    unsafe fn record_clear(&mut self, texture: &Self::Texture);
    /// Clears `textures` to zero in a submission of its own and waits until the device is idle.
    ///
    /// # Safety
    /// The device is idle.
    unsafe fn clear_now(
        &mut self,
        textures: &mut dyn Iterator<Item = &Self::Texture>,
    ) -> Result<(), vk::Result>;
    /// # Safety
    /// No submission uses `texture`.
    unsafe fn destroy(&mut self, texture: Self::Texture);
    /// Waits for frame `frame`'s fence, at most `WAIT_TIMEOUT_NS`.
    fn wait_frame(&mut self, frame: usize) -> Result<(), vk::Result>;
}

/// The texture of a slot. `size` is in texels.
struct Held<T> {
    texture: T,
    set: vk::DescriptorSet,
    size: [u32; 2],
}

/// A released texture. Frame `frame` recorded its clear.
struct Waiting<T> {
    held: Held<T>,
    frame: usize,
}

/// The picture slots of a backend.
pub(super) struct PictureSlots<T> {
    record: PictureRecord,
    /// Indexed by slot.
    slots: Vec<Option<Held<T>>>,
    /// At most [`MAX_DEFERRED_PICTURES`], oldest first.
    deferred: Vec<Waiting<T>>,
    /// The sets that no texture holds.
    free_sets: Vec<vk::DescriptorSet>,
    form: PictureForm,
    pool: vk::DescriptorPool,
}

/// The push constants of a picture draw: the size of the viewport, then that of the texture.
pub(super) fn texture_push(viewport: [f32; 2], [width, height]: [u32; 2]) -> [f32; 4] {
    [viewport[0], viewport[1], width as f32, height as f32]
}

/// Writes the frame's uploads to its staging buffer: both atlases, then the pictures. Returns the
/// buffer, null when there is none.
///
/// # Safety
/// The frame's fence was waited on.
pub(super) unsafe fn stage_frame<'a>(
    staging: &mut Staging<super::HostBuffer>,
    [grey, color]: [&'a UploadPlan<'a>; 2],
    pictures: &'a PictureCopies<'a>,
    ensure: impl FnOnce(&mut Option<super::HostBuffer>, u64, bool) -> Result<(), RenderError>,
) -> Result<vk::Buffer, RenderError> {
    let regions = grey
        .regions
        .iter()
        .chain(&color.regions)
        .chain(&pictures.regions);
    // The pictures follow the colour atlas's bytes.
    let bytes = pictures.staging_bytes.max(color.staging_bytes);
    // SAFETY: this function's contract.
    unsafe { staging.stage(bytes, regions, ensure) }
}

impl<T> PictureSlots<T> {
    /// Creates fail until [`Self::give_sets`] was called.
    pub(super) fn new(form: PictureForm) -> Self {
        Self {
            record: PictureRecord::default(),
            slots: (0..MAX_PICTURE_TEXTURES).map(|_| None).collect(),
            deferred: Vec::with_capacity(MAX_DEFERRED_PICTURES),
            free_sets: Vec::with_capacity(PICTURE_DESCRIPTOR_SETS as usize),
            form,
            pool: vk::DescriptorPool::null(),
        }
    }

    /// Takes the descriptor pool and its sets.
    pub(super) fn give_sets(&mut self, pool: vk::DescriptorPool, sets: &[vk::DescriptorSet]) {
        self.pool = pool;
        self.free_sets.extend_from_slice(sets);
    }

    /// Without free sets every create fails, as when the device is out of memory.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn swap_free_sets(&mut self, sets: &mut Vec<vk::DescriptorSet>) {
        std::mem::swap(&mut self.free_sets, sets);
    }

    /// The pool, null when there is none.
    pub(super) fn take_pool(&mut self) -> vk::DescriptorPool {
        std::mem::take(&mut self.pool)
    }

    pub(super) fn form(&self) -> PictureForm {
        self.form
    }

    pub(super) fn format(&self) -> vk::Format {
        match self.form {
            PictureForm::Unorm => vk::Format::R8G8B8A8_UNORM,
            #[cfg(any(test, feature = "lab"))]
            PictureForm::Srgb => vk::Format::R8G8B8A8_SRGB,
        }
    }

    /// [`PictureRecord::queue`].
    #[cfg(test)]
    pub(super) fn queue(
        &mut self,
        pending: &mut Vec<TextureUpload>,
        new: Vec<TextureUpload>,
        warn: &mut impl FnMut(&'static str),
    ) {
        self.record.queue(pending, new, warn);
    }

    /// [`PictureRecord::queue_with_atlases`]. `max_side` is the device's 2D image limit.
    pub(super) fn queue_with_atlases(
        &mut self,
        pending: &mut Vec<TextureUpload>,
        new: Vec<TextureUpload>,
        max_side: u32,
        warn: &mut impl FnMut(&'static str),
    ) {
        self.record.queue_with_atlases(pending, new, max_side, warn);
    }

    /// [`PictureRecord::stamps_after`].
    pub(super) fn stamps_after(&self, steps: &[TextureUpload]) -> PictureStamps {
        self.record.stamps_after(steps)
    }

    /// The slots that hold a texture.
    pub(super) fn held(&self) -> SlotSet {
        self.record.held()
    }

    /// The set and the size in texels of `slot`'s texture.
    pub(super) fn texture(&self, slot: TextureSlot) -> Option<(vk::DescriptorSet, [u32; 2])> {
        let held = self.slots.get(slot.index() as usize)?.as_ref()?;
        Some((held.set, held.size))
    }

    /// [`PictureRecord::note_planned`].
    pub(super) fn note_planned(&mut self, planned: PlannedFrame) -> Option<&'static str> {
        self.record.note_planned(planned)
    }

    /// [`PictureRecord::take_failed`].
    pub(super) fn take_failed(&mut self) -> SlotSet {
        self.record.take_failed()
    }

    /// Applies the picture steps in `steps`, in order. A create that the device refuses marks its
    /// slot as failed. An error comes only from the wait of a full list, and it fails the frame.
    ///
    /// # Safety
    /// The command buffer of `gpu` is recording outside a render pass and is submitted with frame
    /// `frame`, whose fence was waited on and for which [`Self::settle`] ran. The frame's staging
    /// buffer holds `copies`, made from `steps`.
    pub(super) unsafe fn apply<G: PictureGpu<Texture = T>>(
        &mut self,
        gpu: &mut G,
        frame: usize,
        steps: &[TextureUpload],
        copies: &PictureCopies<'_>,
        warn: &mut impl FnMut(&'static str),
    ) -> Result<(), RenderError> {
        let mut regions = copies.regions.iter();
        for step in steps {
            let TextureUpload::Picture(step) = step else {
                continue;
            };
            match step {
                // SAFETY: this function's contract.
                PictureUpload::Release { slot } => unsafe { self.release(gpu, frame, *slot) }?,
                PictureUpload::Create {
                    slot,
                    width,
                    height,
                    ..
                } => {
                    let offset = regions.next().map(|region| region.offset);
                    let create = Create {
                        slot: *slot,
                        size: [*width, *height],
                        offset,
                    };
                    // SAFETY: this function's contract. `copies` lists its offsets in the order of
                    // the creates.
                    unsafe { self.create(gpu, frame, create, warn) }?;
                }
            }
        }
        Ok(())
    }

    /// Clears the texture of `slot`, if it has one, and defers its end to the frame's fence.
    ///
    /// # Safety
    /// As [`Self::apply`].
    unsafe fn release<G: PictureGpu<Texture = T>>(
        &mut self,
        gpu: &mut G,
        frame: usize,
        slot: TextureSlot,
    ) -> Result<(), RenderError> {
        let Some(held) = self
            .slots
            .get_mut(slot.index() as usize)
            .and_then(Option::take)
        else {
            return Ok(());
        };
        self.record.emptied(slot);
        // SAFETY: the command buffer is outside a render pass (caller), and `settle` destroys the
        // texture only after the frame's fence.
        unsafe { gpu.record_clear(&held.texture) };
        // SAFETY: this function's contract.
        unsafe { self.defer(gpu, frame, held) }
    }

    /// Puts `held` in the list of waiting textures. A full list first waits for its oldest frame.
    ///
    /// # Safety
    /// As [`Self::apply`].
    unsafe fn defer<G: PictureGpu<Texture = T>>(
        &mut self,
        gpu: &mut G,
        frame: usize,
        held: Held<T>,
    ) -> Result<(), RenderError> {
        if self.deferred.len() == MAX_DEFERRED_PICTURES {
            let oldest = self.deferred[0].frame;
            // A frame releases each slot at most once, so its own entries cannot fill the list.
            // Waiting for this frame's fence would never end.
            if oldest == frame {
                return Err(RenderError::Unsupported("picture deferred list"));
            }
            gpu.wait_frame(oldest).map_err(vk_err)?;
            // SAFETY: the fence of frame `oldest` has signalled.
            unsafe { self.settle(gpu, oldest) };
        }
        debug_assert!(self.deferred.len() < MAX_DEFERRED_PICTURES, "settled above");
        self.deferred.push(Waiting { held, frame });
        Ok(())
    }

    /// Makes a texture and records its copy.
    ///
    /// # Safety
    /// As [`Self::apply`], and the staging buffer holds the pixels at `create.offset`.
    unsafe fn create<G: PictureGpu<Texture = T>>(
        &mut self,
        gpu: &mut G,
        frame: usize,
        create: Create,
        warn: &mut impl FnMut(&'static str),
    ) -> Result<(), RenderError> {
        let Create { slot, size, offset } = create;
        // The plan never creates into a full slot. If it did, the old texture would not be lost.
        // SAFETY: this function's contract.
        unsafe { self.release(gpu, frame, slot) }?;
        let (Some(offset), Some(set)) = (offset, self.free_sets.pop()) else {
            warn(WARN_PICTURE_CREATE_FAILED);
            self.record.fail(slot);
            return Ok(());
        };
        // SAFETY: a set becomes free only after the fence of the frame that released its texture.
        match unsafe { gpu.create(size, self.format(), set) } {
            Ok(texture) => {
                // SAFETY: the texture was just made, and the staging buffer holds its pixels
                // (caller).
                unsafe { gpu.record_copy(&texture, size, offset) };
                self.slots[slot.index() as usize] = Some(Held { texture, set, size });
                self.record.filled(slot);
            }
            Err(_) => {
                self.free_sets.push(set);
                warn(WARN_PICTURE_CREATE_FAILED);
                self.record.fail(slot);
            }
        }
        Ok(())
    }

    /// Destroys the textures whose clear frame `frame` recorded.
    ///
    /// # Safety
    /// The fence of the frame's last submission has signalled.
    pub(super) unsafe fn settle<G: PictureGpu<Texture = T>>(&mut self, gpu: &mut G, frame: usize) {
        let mut i = 0;
        while i < self.deferred.len() {
            if self.deferred[i].frame == frame {
                let waiting = self.deferred.remove(i);
                // SAFETY: the frame that cleared the texture is done, and no later frame used it.
                unsafe { self.free(gpu, waiting.held) };
            } else {
                i += 1;
            }
        }
    }

    /// Destroys `held` and frees its set.
    ///
    /// # Safety
    /// No submission uses the texture or its set.
    unsafe fn free<G: PictureGpu<Texture = T>>(&mut self, gpu: &mut G, held: Held<T>) {
        // SAFETY: this function's contract.
        unsafe { gpu.destroy(held.texture) };
        self.free_sets.push(held.set);
    }

    /// The purge: clears and frees every waiting texture, and those whose release is still in
    /// `pending`, which is taken out. The waiting ones are cleared again, since the frame that
    /// recorded their clear may not have been submitted. After an error nothing is freed, and the
    /// backend's drop clears them.
    ///
    /// # Safety
    /// The device is idle.
    pub(super) unsafe fn purge<G: PictureGpu<Texture = T>>(
        &mut self,
        gpu: &mut G,
        pending: &mut Vec<TextureUpload>,
    ) -> Result<(), vk::Result> {
        let queued = self.record.queued_releases(pending);
        if queued.is_empty() && self.deferred.is_empty() {
            return Ok(());
        }
        let slots = &self.slots;
        let mut textures = queued
            .iter()
            .filter_map(|slot| slots[slot.index() as usize].as_ref())
            .chain(self.deferred.iter().map(|waiting| &waiting.held))
            .map(|held| &held.texture);
        // SAFETY: the device is idle (caller).
        unsafe { gpu.clear_now(&mut textures) }?;
        while let Some(waiting) = self.deferred.pop() {
            // SAFETY: the device is idle, also after the clear.
            unsafe { self.free(gpu, waiting.held) };
        }
        for slot in queued.iter() {
            if let Some(held) = self.slots[slot.index() as usize].take() {
                self.record.emptied(slot);
                // SAFETY: as above.
                unsafe { self.free(gpu, held) };
            }
        }
        drop_releases(pending, queued);
        Ok(())
    }

    /// Clears every texture, waiting ones included, and waits until the device is idle.
    ///
    /// # Safety
    /// The device is idle.
    pub(super) unsafe fn clear_all<G: PictureGpu<Texture = T>>(
        &self,
        gpu: &mut G,
    ) -> Result<(), vk::Result> {
        if self.record.held().is_empty() && self.deferred.is_empty() {
            return Ok(());
        }
        let mut textures = self
            .slots
            .iter()
            .flatten()
            .chain(self.deferred.iter().map(|waiting| &waiting.held))
            .map(|held| &held.texture);
        // SAFETY: the device is idle (caller).
        unsafe { gpu.clear_now(&mut textures) }
    }

    /// Destroys every texture without a clear. Call [`Self::clear_all`] first, unless the device is
    /// lost.
    ///
    /// # Safety
    /// The device is idle or lost.
    pub(super) unsafe fn destroy_all<G: PictureGpu<Texture = T>>(&mut self, gpu: &mut G) {
        while let Some(waiting) = self.deferred.pop() {
            // SAFETY: the device is idle or lost (caller).
            unsafe { self.free(gpu, waiting.held) };
        }
        for slot in 0..MAX_PICTURE_TEXTURES {
            if let Some(held) = self.slots[slot as usize].take() {
                self.record.emptied(TextureSlot::new(slot));
                // SAFETY: as above.
                unsafe { self.free(gpu, held) };
            }
        }
    }
}

/// One picture to create. `offset` is where its pixels are in staging, `None` when they got no
/// place.
struct Create {
    slot: TextureSlot,
    size: [u32; 2],
    offset: Option<u64>,
}

#[cfg(test)]
mod tests;
