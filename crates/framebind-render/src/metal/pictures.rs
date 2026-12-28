//! The picture slots: one `RGBA8Unorm` texture for each. The twin of `vulkan/pictures/`.
//!
//! The copy of a create writes every texel, so what a new texture held before is never drawn. When
//! Metal makes no texture, the slot is marked failed with a warning and the frame goes on. A
//! released texture goes to `released.rs`, which zeroes it before it is freed.
//!
//! A picture can be secret: nothing here prints a texel, a size or a slot.

use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLBuffer, MTLCommandBuffer, MTLCommandEncoder, MTLOrigin,
    MTLPixelFormat, MTLSize, MTLStorageMode, MTLTexture,
};

use super::METAL_ALLOCATION_FAILED;
use super::atlas::sampled_texture;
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

/// The bytes are sRGB-encoded. The shader decodes them, not the sampler.
const PICTURE_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA8Unorm;

const PICTURE_TEXEL_BYTES: usize = 4;

pub(crate) struct Pictures {
    record: PictureRecord,
    /// One entry for each slot.
    textures: Vec<Option<Texture>>,
    /// The creates that follow fail as Metal's would.
    #[cfg(test)]
    pub(crate) refuse_creates: bool,
}

impl Pictures {
    pub(crate) fn new() -> Pictures {
        Pictures {
            record: PictureRecord::default(),
            textures: (0..MAX_PICTURE_TEXTURES).map(|_| None).collect(),
            #[cfg(test)]
            refuse_creates: false,
        }
    }

    pub(super) fn record(&mut self) -> &mut PictureRecord {
        &mut self.record
    }

    /// The number of the picture in each slot once `steps` are encoded.
    pub(super) fn stamps_after(&self, steps: &[TextureUpload]) -> PictureStamps {
        self.record.stamps_after(steps)
    }

    /// The slots a draw can bind.
    pub(super) fn held(&self) -> SlotSet {
        self.record.held()
    }

    pub(super) fn texture(&self, slot: TextureSlot) -> Option<&ProtocolObject<dyn MTLTexture>> {
        self.textures.get(slot.index() as usize)?.as_deref()
    }

    /// Carries out the picture steps in order. A released texture goes to `released`, for the
    /// caller to zero in this frame. The pixels of the creates are copied from `staging`, where
    /// `copies` places them.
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
                    // The plan refuses a create into a filled slot. Should one get here, its
                    // texture is still zeroed.
                    self.release(released, *slot);
                    // One region for each create, in the same order (`picture_copies`).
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

    fn new_texture(&self, device: &Device, region: &CopyRegion<'_>) -> Option<Texture> {
        #[cfg(test)]
        if self.refuse_creates {
            return None;
        }
        let size = [region.w, region.h];
        sampled_texture(device, PICTURE_FORMAT, size, MTLStorageMode::Private).ok()
    }

    /// A slot has at most one create in a frame, so no two copies share a texture.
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
            // A create that Metal refused left its slot empty.
            if let Some(texture) = self.texture(slot) {
                copy_region(&blit, staging, region, texture);
            }
        }
        blit.endEncoding();
        Ok(())
    }

    fn release(&mut self, released: &mut Released, slot: TextureSlot) {
        let held = self.textures.get_mut(slot.index() as usize);
        if let Some(texture) = held.and_then(Option::take) {
            self.record.emptied(slot);
            released.push(texture);
        }
    }

    /// The textures whose release no frame drew yet, with their slots.
    pub(super) fn queued_releases(&self, pending: &[TextureUpload]) -> (Vec<Texture>, SlotSet) {
        let queued = self.record.queued_releases(pending);
        let textures = queued
            .iter()
            .filter_map(|slot| self.textures[slot.index() as usize].clone())
            .collect();
        (textures, queued)
    }

    /// Frees the textures of `queued` and takes their releases out of `pending`. Call it only once
    /// a command buffer that zeroed them has the status `Completed`.
    pub(super) fn free_queued(&mut self, queued: SlotSet, pending: &mut Vec<TextureUpload>) {
        for slot in queued.iter() {
            self.textures[slot.index() as usize] = None;
            self.record.emptied(slot);
        }
        drop_releases(pending, queued);
    }

    pub(super) fn textures(&self) -> impl Iterator<Item = &Texture> {
        self.textures.iter().flatten()
    }
}

/// Copies `region` from `staging` to `texture`.
fn copy_region(
    blit: &ProtocolObject<dyn MTLBlitCommandEncoder>,
    staging: &ProtocolObject<dyn MTLBuffer>,
    region: &CopyRegion<'_>,
    texture: &ProtocolObject<dyn MTLTexture>,
) {
    let row_bytes = region.w as usize * PICTURE_TEXEL_BYTES;
    // SAFETY: `Staging::stage_into` wrote the region's `row_bytes * h` bytes at `region.offset`, so
    // no byte past the buffer is read. The texture has its region's size. The offset is a multiple
    // of 4, the texel size. The command buffer retains both objects.
    unsafe {
        blit.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
            staging,
            region.offset as usize,
            row_bytes,
            row_bytes * region.h as usize,
            MTLSize {
                width: region.w as usize,
                height: region.h as usize,
                depth: 1,
            },
            texture,
            0,
            0,
            MTLOrigin {
                x: region.x as usize,
                y: region.y as usize,
                z: 0,
            },
        );
    }
}
