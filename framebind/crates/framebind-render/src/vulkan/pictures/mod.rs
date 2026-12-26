//! The picture slots of the Vulkan backend: one texture of its own for each slot, made from the
//! picture steps the picture plan keeps.
//!
//! - **The table** holds [`MAX_PICTURE_TEXTURES`] entries, made once, each a texture or none. A
//!   texture is an image of the picture's size (`R8G8B8A8_UNORM` in form U, `R8G8B8A8_SRGB` under
//!   `RendererStage::PictureSrgbTexture`), its memory, its view and a descriptor set of its own
//!   that names the view and the two samplers of the glyph atlases' set layout.
//! - **The command buffer** of a frame's steps is the frame's own, before its render pass, or the glass
//!   pass's when the frame draws a glass backdrop, before the backdrops, which sample the slots too. The two
//!   go to the queue in one submission, that one first, so its barriers and the frame's fence hold for both.
//! - **A create** takes a free set, makes the image and records, in that command buffer, the copy of its pixels from the frame's staging buffer, where they
//!   follow the glyph atlases' bytes. The staging slot counts them as written, so D-SEC-08's wipe
//!   at the slot's next use covers them ([`stage_frame`]). A create the GPU refuses counts one
//!   `PictureCreateFailed`, marks its slot failed and takes it out of the plan: the image cache
//!   takes a failed slot back with no release.
//! - **A release** records a clear of the image to zero in that command buffer, ordered
//!   after every earlier read of it, and moves the texture with its set to the deferred list. The
//!   entry is destroyed, and its set freed, once the fence of the frame that recorded the clear has
//!   signalled ([`PictureSlots::settle`]), so no pending command buffer still binds the set.
//! - **The deferred list** holds [`MAX_DEFERRED_PICTURES`] entries, made once. With two frames in
//!   flight one slot can wait there twice (release and create in one frame, release again in the
//!   next), so the list can fill: a release that finds it full first waits for the fence of the
//!   oldest entry's frame and destroys that frame's entries.
//! - **Sets.** A set travels with its texture into the deferred list, so a create never rewrites a
//!   set a pending command buffer bound: the pool holds [`PICTURE_DESCRIPTOR_SETS`], one for each
//!   slot and one for each deferred entry.
//! - **The purge** ([`PictureSlots::purge`], the device idle) destroys the deferred entries and
//!   clears and frees the slots whose release is still queued because no frame of the purge drew
//!   it. A live slot the core did not release keeps its texture: a create that came after the
//!   releases is the core's to keep.
//! - **The drop** clears every texture, live and deferred, then destroys it
//!   ([`PictureSlots::clear_all`], [`PictureSlots::destroy_all`]); after a lost device it destroys
//!   them without the clear (D-SEC-11).
//!
//! The decisions are pure, over [`PictureGpu`], and tested with a fake. The Vulkan calls
//! (`gpu.rs`) and the backend's glue (`backend.rs`) run only on a device.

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

/// The most released textures that wait for the fence of the frame that recorded their clear.
/// A release that finds the list full first waits for the oldest entry's frame and destroys its
/// entries.
pub(super) const MAX_DEFERRED_PICTURES: usize = MAX_PICTURE_TEXTURES as usize;

/// The descriptor sets the picture pool holds: one for each slot's texture and one for each
/// entry of the deferred list, since a set waits there with its texture.
pub(super) const PICTURE_DESCRIPTOR_SETS: u32 = 2 * MAX_PICTURE_TEXTURES;

/// The device side of the picture slots, called by [`PictureSlots`].
pub(super) trait PictureGpu {
    /// A texture: an image, its memory and its view.
    type Texture;

    /// Makes a texture of `size` texels in `format` and writes `set` to name its view with the
    /// atlases' two samplers.
    ///
    /// # Safety
    /// `set` is free: no pending command buffer binds it.
    unsafe fn create(
        &mut self,
        size: [u32; 2],
        format: vk::Format,
        set: vk::DescriptorSet,
    ) -> Result<Self::Texture, vk::Result>;
    /// Records the copy of `size` texels from `offset` of the frame's staging buffer into `texture`, which
    /// ends ready to sample. It goes outside a render pass into the buffer of the frame that runs first: its
    /// own, or the one its glass backdrops are drawn in.
    ///
    /// # Safety
    /// `texture` was just made and the staging buffer holds its pixels at `offset`.
    unsafe fn record_copy(&mut self, texture: &Self::Texture, size: [u32; 2], offset: u64);
    /// Records, where [`PictureGpu::record_copy`] does, a clear of `texture` to zero, after every earlier
    /// read of it.
    ///
    /// # Safety
    /// `texture` is the backend's and is destroyed only after the frame's fence.
    unsafe fn record_clear(&mut self, texture: &Self::Texture);
    /// Clears each of `textures` to zero in a submission of its own and waits for the device to
    /// go idle; nothing for none.
    ///
    /// # Safety
    /// The device is idle.
    unsafe fn clear_now(
        &mut self,
        textures: &mut dyn Iterator<Item = &Self::Texture>,
    ) -> Result<(), vk::Result>;
    /// Destroys `texture`.
    ///
    /// # Safety
    /// No submission that is pending or not finished uses `texture`.
    unsafe fn destroy(&mut self, texture: Self::Texture);
    /// Waits for frame `frame`'s fence, at most `WAIT_TIMEOUT_NS`.
    fn wait_frame(&mut self, frame: usize) -> Result<(), vk::Result>;
}

/// A slot's texture, with its set and its size in texels.
struct Held<T> {
    texture: T,
    set: vk::DescriptorSet,
    size: [u32; 2],
}

/// A released texture, waiting for the fence of frame `frame`, which recorded its clear.
struct Waiting<T> {
    held: Held<T>,
    frame: usize,
}

/// The picture slots of one backend: the record of what each slot holds, with the plan that checks
/// their steps, the table, the deferred list and the free descriptor sets.
pub(super) struct PictureSlots<T> {
    record: PictureRecord,
    /// One entry for each slot, made once.
    slots: Vec<Option<Held<T>>>,
    /// Made once with room for [`MAX_DEFERRED_PICTURES`].
    deferred: Vec<Waiting<T>>,
    /// The sets no texture holds, made once with room for [`PICTURE_DESCRIPTOR_SETS`].
    free_sets: Vec<vk::DescriptorSet>,
    form: PictureForm,
    /// The pool the sets come from; null until the backend makes it.
    pool: vk::DescriptorPool,
}

/// The push of a texture step: the viewport's width and height, then the slot texture's width
/// and height as the atlas size the picture shaders read (`pc.atlas_size`).
pub(super) fn texture_push(viewport: [f32; 2], [width, height]: [u32; 2]) -> [f32; 4] {
    [viewport[0], viewport[1], width as f32, height as f32]
}

/// Writes the frame's uploads to its staging slot: the regions of both glyph atlases, then the
/// picture creates' pixels, counting every byte up to the last create's end as written, so the
/// slot's next use wipes the pictures with the glyphs (D-SEC-08). Returns the buffer to copy
/// from, null when there is none.
///
/// # Safety
/// The frame's fence was waited on, so the GPU is done with the slot's buffer.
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
    // The picture bytes follow the colour atlas's, so their end is the frame's end.
    let bytes = pictures.staging_bytes.max(color.staging_bytes);
    // SAFETY: the frame's fence was waited on (this function's contract).
    unsafe { staging.stage(bytes, regions, ensure) }
}

impl<T> PictureSlots<T> {
    /// The slots with no texture, in `form`, with no set until [`Self::give_sets`].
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

    /// Takes the pool and the sets made from it, once, at the backend's start.
    pub(super) fn give_sets(&mut self, pool: vk::DescriptorPool, sets: &[vk::DescriptorSet]) {
        self.pool = pool;
        self.free_sets.extend_from_slice(sets);
    }

    /// Tests: the free sets change places with `sets`. With none left every create is refused, as one is that
    /// the device has no memory for.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn swap_free_sets(&mut self, sets: &mut Vec<vk::DescriptorSet>) {
        std::mem::swap(&mut self.free_sets, sets);
    }

    /// The pool, null once taken or before it was made.
    pub(super) fn take_pool(&mut self) -> vk::DescriptorPool {
        std::mem::take(&mut self.pool)
    }

    /// The colour form of the textures.
    pub(super) fn form(&self) -> PictureForm {
        self.form
    }

    /// The format of the textures in this colour form.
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

    /// The slots that hold a texture a draw can bind.
    pub(super) fn held(&self) -> SlotSet {
        self.record.held()
    }

    /// The descriptor set and the size in texels of `slot`'s texture, while it has one.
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

    /// Applies the picture steps of `steps`, the frame's queue, in order: a release records its
    /// texture's clear and defers it, a create makes a texture and records its copy from the
    /// staging region `copies` gives it. Fails only when the deferred list is full and the wait
    /// for its oldest frame fails: the frame fails, and the backend's drop clears every texture.
    ///
    /// # Safety
    /// The gpu's command buffer is frame `frame`'s or goes to the queue before it in the same submission,
    /// recording outside a render pass; the frame's fence was waited on and [`Self::settle`] ran for it; the frame's staging buffer
    /// holds `copies`, made from `steps`.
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
                    // SAFETY: this function's contract; `offset` is the region `copies` placed
                    // for this create, the creates' order being the steps'.
                    unsafe { self.create(gpu, frame, create, warn) }?;
                }
            }
        }
        Ok(())
    }

    /// Records the clear of `slot`'s texture, when it has one, and defers it to frame `frame`'s
    /// fence.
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
        // SAFETY: the command buffer records frame `frame` outside its render pass (caller), and
        // the texture is destroyed only once that frame's fence signalled (`settle`).
        unsafe { gpu.record_clear(&held.texture) };
        // SAFETY: as above.
        unsafe { self.defer(gpu, frame, held) }
    }

    /// Puts `held`, whose clear frame `frame` recorded, in the deferred list; a full list first
    /// waits for the fence of its oldest entry's frame and destroys that frame's entries.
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
            // The plan keeps at most one release of a slot in a frame's queue (a release after a
            // create cancels the create, and a second release finds the slot free), so a list
            // full of this frame's own entries cannot happen; if it did, waiting for this frame's
            // fence would never end.
            if oldest == frame {
                return Err(RenderError::Unsupported("picture deferred list"));
            }
            gpu.wait_frame(oldest).map_err(vk_err)?;
            // SAFETY: the fence of frame `oldest` signalled just above.
            unsafe { self.settle(gpu, oldest) };
        }
        debug_assert!(self.deferred.len() < MAX_DEFERRED_PICTURES, "settled above");
        self.deferred.push(Waiting { held, frame });
        Ok(())
    }

    /// Makes `create`'s texture and records its copy; a refused one fails its slot.
    ///
    /// # Safety
    /// As [`Self::apply`], and `create.offset` is where the staging buffer holds its pixels.
    unsafe fn create<G: PictureGpu<Texture = T>>(
        &mut self,
        gpu: &mut G,
        frame: usize,
        create: Create,
        warn: &mut impl FnMut(&'static str),
    ) -> Result<(), RenderError> {
        let Create { slot, size, offset } = create;
        // The plan keeps no create into a slot with a picture; a texture left here is released
        // first all the same, so none is lost.
        // SAFETY: as `apply`.
        unsafe { self.release(gpu, frame, slot) }?;
        let (Some(offset), Some(set)) = (offset, self.free_sets.pop()) else {
            warn(WARN_PICTURE_CREATE_FAILED);
            self.record.fail(slot);
            return Ok(());
        };
        // SAFETY: `set` was free: a set leaves the deferred list only after the fence of the frame
        // that released its texture, which every earlier bind of it precedes.
        match unsafe { gpu.create(size, self.format(), set) } {
            Ok(texture) => {
                // SAFETY: the texture was just made; the staging buffer holds its pixels at
                // `offset` (caller).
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

    /// Destroys the deferred entries of frame `frame` and frees their sets.
    ///
    /// # Safety
    /// Frame `frame`'s fence signalled after its last submission.
    pub(super) unsafe fn settle<G: PictureGpu<Texture = T>>(&mut self, gpu: &mut G, frame: usize) {
        let mut i = 0;
        while i < self.deferred.len() {
            if self.deferred[i].frame == frame {
                let waiting = self.deferred.remove(i);
                // SAFETY: the frame that recorded its clear is done (caller), and every frame that
                // bound it came before that one.
                unsafe { self.free(gpu, waiting.held) };
            } else {
                i += 1;
            }
        }
    }

    /// Destroys `held` and puts its set back.
    ///
    /// # Safety
    /// No submission that is pending or not finished uses the texture or its set.
    unsafe fn free<G: PictureGpu<Texture = T>>(&mut self, gpu: &mut G, held: Held<T>) {
        // SAFETY: the caller's duty.
        unsafe { gpu.destroy(held.texture) };
        self.free_sets.push(held.set);
    }

    /// The purge's step, the device idle: clears on the GPU, in one submission, every deferred
    /// texture and the live textures whose release `pending` still holds (no frame of the purge
    /// drew it), then frees them all and takes those releases out of `pending`. The deferred ones
    /// are cleared again because the frame that recorded their clear may never have been
    /// submitted (its present failed). A slot the core did not release keeps its texture. When the
    /// clear fails nothing is freed and `pending` keeps its releases: the drop clears them.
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
            // SAFETY: the device is idle (caller), the clear included.
            unsafe { self.free(gpu, waiting.held) };
        }
        for slot in queued.iter() {
            if let Some(held) = self.slots[slot.index() as usize].take() {
                self.record.emptied(slot);
                // SAFETY: the device is idle (caller), the clear included.
                unsafe { self.free(gpu, held) };
            }
        }
        drop_releases(pending, queued);
        Ok(())
    }

    /// Clears every texture, live and deferred, to zero on the GPU and waits for it, so their
    /// memory holds no picture when it is freed; nothing when there is none.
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

    /// Destroys every texture, live and deferred, with no clear: after [`Self::clear_all`], or
    /// after a lost device, when nothing can be submitted.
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

/// One picture create as `apply` carries it out: its slot, its size and where its pixels are in
/// staging (`None` when no region was placed for it).
struct Create {
    slot: TextureSlot,
    size: [u32; 2],
    offset: Option<u64>,
}

#[cfg(test)]
mod tests;
