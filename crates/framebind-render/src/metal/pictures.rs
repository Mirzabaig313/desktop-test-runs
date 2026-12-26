//! The picture slots of the Metal backend: one `RGBA8Unorm` texture of its own for each slot
//! (colour form U: the shader decodes the sRGB bytes), made from the picture steps the picture plan
//! keeps. The twin of `vulkan/pictures/`; what both know of a slot is
//! [`PictureRecord`].
//!
//! - **A create** makes the texture and copies its pixels from the frame's staging buffer, where
//!   they follow the glyph atlases' bytes, so the staging slot's next use wipes them. The copy
//!   writes every texel, so nothing a new texture held before is ever drawn. A texture Metal does
//!   not make counts one `PictureCreateFailed` and marks its slot failed; the frame goes on.
//! - **A release** hands the texture to `released.rs`: the frame's command buffer zeroes it, and it is
//!   freed once that buffer is seen ended without an error.
//! - **The purge** ([`Pictures::queued_releases`], [`Pictures::free_queued`]) zeroes and frees, with
//!   no frame, the textures whose release is still queued.
//! - **The drop** zeroes every texture, and hands those it could not to `owed.rs`.
//!
//! A picture is what the user may keep secret: nothing here prints a texel, a size or a slot.

use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLBuffer, MTLCommandBuffer, MTLCommandEncoder, MTLPixelFormat, MTLTexture};

use super::METAL_ALLOCATION_FAILED;
use super::atlas::{copy_region, sampled_texture};
use super::device::Device;
use super::owed::Texture;
use super::released::Released;
use crate::backend::{
    MAX_PICTURE_TEXTURES, PictureUpload, RenderError, SlotSet, TextureSlot, TextureUpload,
};
use crate::picture_plan::{
    PictureCopies, PictureRecord, PictureStamps, WARN_PICTURE_CREATE_FAILED, drop_releases,
};
use crate::upload_plan::CopyRegion;
use crate::warnings::WarningLog;

/// The format of a slot's texture: premultiplied bytes, sRGB-encoded, that the sampler does not
/// decode.
const PICTURE_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA8Unorm;

/// The bytes of one texel of [`PICTURE_FORMAT`].
const PICTURE_TEXEL_BYTES: usize = 4;

/// The picture slots of one renderer.
pub(crate) struct Pictures {
    record: PictureRecord,
    /// One entry for each slot, made once.
    textures: Vec<Option<Texture>>,
    /// Tests: the creates that follow fail as Metal's would.
    #[cfg(test)]
    pub(crate) refuse_creates: bool,
}

impl Pictures {
    /// The slots with no texture. It asks Metal for nothing.
    pub(crate) fn new() -> Pictures {
        Pictures {
            record: PictureRecord::default(),
            textures: (0..MAX_PICTURE_TEXTURES).map(|_| None).collect(),
            #[cfg(test)]
            refuse_creates: false,
        }
    }

    /// What the slots hold and which failed.
    pub(super) fn record(&mut self) -> &mut PictureRecord {
        &mut self.record
    }

    /// The number of the picture in each slot once `steps`, the frame's queue, are encoded.
    pub(super) fn stamps_after(&self, steps: &[TextureUpload]) -> PictureStamps {
        self.record.stamps_after(steps)
    }

    /// The slots a draw can bind.
    pub(super) fn held(&self) -> SlotSet {
        self.record.held()
    }

    /// The texture of `slot`, while it has one.
    pub(super) fn texture(&self, slot: TextureSlot) -> Option<&ProtocolObject<dyn MTLTexture>> {
        self.textures.get(slot.index() as usize)?.as_deref()
    }

    /// Carries out the picture steps of `steps`, the frame's queue, in order: each released texture
    /// goes to `released`, which the caller has the frame's command buffer zero, and the copies of the
    /// creates' pixels are encoded into `command_buffer`, before any pass that samples a picture.
    /// `staging` holds `copies`, made from `steps`, at their offsets (`None` only when there are none).
    ///
    /// # Errors
    /// An encoder Metal does not make: the frame fails, and the renderer's drop zeroes every texture.
    pub(super) fn encode_steps(
        &mut self,
        device: &Device,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        released: &mut Released,
        steps: &[TextureUpload],
        (copies, staging): (&PictureCopies<'_>, Option<&ProtocolObject<dyn MTLBuffer>>),
        warnings: &mut WarningLog,
    ) -> Result<(), RenderError> {
        let mut regions = copies.regions.iter();
        for step in steps {
            let TextureUpload::Picture(step) = step else {
                continue;
            };
            match step {
                PictureUpload::Release { slot } => {
                    self.release(released, *slot);
                }
                PictureUpload::Create { slot, .. } => {
                    // The plan keeps no create into a slot with a picture; a texture left here is
                    // released first all the same, so none goes unzeroed.
                    self.release(released, *slot);
                    // One region for each create, in the steps' order (`picture_copies`).
                    let region = regions.next();
                    if let Some(texture) = region.and_then(|r| self.new_texture(device, r)) {
                        self.textures[slot.index() as usize] = Some(texture);
                        self.record.filled(*slot);
                    } else {
                        warnings.note(WARN_PICTURE_CREATE_FAILED);
                        self.record.fail(*slot);
                    }
                }
            }
        }
        match staging {
            Some(staging) if !copies.regions.is_empty() => {
                self.encode_copies(command_buffer, steps, copies, staging)
            }
            _ => Ok(()),
        }
    }

    /// A texture for the pixels of `region`, or `None` when Metal makes none.
    fn new_texture(&self, device: &Device, region: &CopyRegion<'_>) -> Option<Texture> {
        #[cfg(test)]
        if self.refuse_creates {
            return None;
        }
        sampled_texture(device, PICTURE_FORMAT, [region.w, region.h]).ok()
    }

    /// Encodes the copy of each create's pixels to the texture its slot has now, in one blit
    /// encoder. A slot has at most one create in a frame's steps, so no two copies share a texture.
    fn encode_copies(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        steps: &[TextureUpload],
        copies: &PictureCopies<'_>,
        staging: &ProtocolObject<dyn MTLBuffer>,
    ) -> Result<(), RenderError> {
        let blit = command_buffer
            .blitCommandEncoder()
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
        let slots = steps.iter().filter_map(|step| match step {
            TextureUpload::Picture(PictureUpload::Create { slot, .. }) => Some(*slot),
            _ => None,
        });
        for (slot, region) in slots.zip(&copies.regions) {
            // A refused create left its slot with no texture.
            if let Some(texture) = self.texture(slot) {
                copy_region(&blit, staging, PICTURE_TEXEL_BYTES, region, texture);
            }
        }
        blit.endEncoding();
        Ok(())
    }

    /// Hands `slot`'s texture, when it has one, to `released`.
    fn release(&mut self, released: &mut Released, slot: TextureSlot) {
        let held = self.textures.get_mut(slot.index() as usize);
        if let Some(texture) = held.and_then(Option::take) {
            self.record.emptied(slot);
            released.push(texture);
        }
    }

    /// The textures whose release `pending` still holds, as no frame drew it, with their slots. A slot
    /// the core did not release is not among them.
    pub(super) fn queued_releases(&self, pending: &[TextureUpload]) -> (Vec<Texture>, SlotSet) {
        let queued = self.record.queued_releases(pending);
        let textures = queued
            .iter()
            .filter_map(|slot| self.textures[slot.index() as usize].clone())
            .collect();
        (textures, queued)
    }

    /// Frees the textures of `queued` and takes their releases out of `pending`. Call it only once a
    /// command buffer that zeroed them has the status `Completed`.
    pub(super) fn free_queued(&mut self, queued: SlotSet, pending: &mut Vec<TextureUpload>) {
        for slot in queued.iter() {
            self.textures[slot.index() as usize] = None;
            self.record.emptied(slot);
        }
        drop_releases(pending, queued);
    }

    /// The textures of the slots.
    pub(super) fn textures(&self) -> impl Iterator<Item = &Texture> {
        self.textures.iter().flatten()
    }
}
