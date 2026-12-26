//! The picture slots of the Direct3D 11 backend: one `R8G8B8A8_UNORM` texture for each slot (colour
//! form U: the shader decodes the premultiplied sRGB bytes), made from the picture steps the picture
//! plan keeps. The twin of `metal/pictures.rs`; what both know of a slot is [`PictureRecord`].
//!
//! - **A create** makes the texture with the picture's pixels as its initial data, so nothing the
//!   memory held before is ever drawn; Direct3D copies them before the call returns, and the step's
//!   pixels are wiped when it drops. A texture Direct3D does not make counts one
//!   `PictureCreateFailed` and marks its slot failed; the frame goes on.
//! - **A release** queues a clear of the texture to zero and lets it go: Direct3D frees it only after
//!   the clear.
//! - **The purge** clears and lets go, with no frame, the textures whose release is still queued.
//! - **The drop** clears and lets go every texture.
//!
//! A picture is what the user may keep secret: nothing here prints a texel, a size or a slot.

use windows::Win32::Graphics::Direct3D11::{D3D11_SUBRESOURCE_DATA, ID3D11ShaderResourceView};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM};

use super::atlas::{SAMPLED_BIND, Sampled};
use super::device::Gpu;
use super::output::texture_desc;
use crate::backend::{MAX_PICTURE_TEXTURES, PictureUpload, SlotSet, TextureSlot, TextureUpload};
use crate::picture_plan::{PictureRecord, WARN_PICTURE_CREATE_FAILED, drop_releases};
use crate::warnings::WarningLog;

/// The format of a slot's texture: premultiplied bytes, sRGB-encoded, that a load does not decode.
const PICTURE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;

/// The bytes of one texel of [`PICTURE_FORMAT`].
const PICTURE_TEXEL_BYTES: u32 = 4;

/// The picture slots of one renderer.
pub(crate) struct Pictures {
    record: PictureRecord,
    /// One entry for each slot, made once.
    textures: Vec<Option<Sampled>>,
}

impl Pictures {
    /// The slots with no texture. It asks Direct3D for nothing.
    pub(crate) fn new() -> Pictures {
        Pictures {
            record: PictureRecord::default(),
            textures: (0..MAX_PICTURE_TEXTURES).map(|_| None).collect(),
        }
    }

    /// What the slots hold and which failed.
    pub(crate) fn record(&mut self) -> &mut PictureRecord {
        &mut self.record
    }

    /// The slots a draw can bind.
    pub(crate) fn held(&self) -> SlotSet {
        self.record.held()
    }

    /// The view of `slot`'s texture and its width and height, while it has one.
    pub(crate) fn view(&self, slot: TextureSlot) -> Option<(&ID3D11ShaderResourceView, [u32; 2])> {
        let texture = self.textures.get(slot.index() as usize)?.as_ref()?;
        Some((&texture.view, texture.size))
    }

    /// Carries out the picture steps of `steps`, the frame's queue, in order, before any draw that
    /// reads a picture.
    pub(crate) fn apply(&mut self, gpu: &Gpu, steps: &[TextureUpload], warnings: &mut WarningLog) {
        for step in steps {
            match step {
                TextureUpload::Picture(PictureUpload::Release { slot }) => self.release(gpu, *slot),
                TextureUpload::Picture(PictureUpload::Create {
                    slot,
                    width,
                    height,
                    pixels,
                    ..
                }) => {
                    // The plan keeps no create into a slot with a picture; a texture left here is
                    // released first all the same, so none goes uncleared.
                    self.release(gpu, *slot);
                    match picture_texture(gpu, [*width, *height], pixels) {
                        Some(texture) => {
                            self.textures[slot.index() as usize] = Some(texture);
                            self.record.filled(*slot);
                        }
                        None => {
                            warnings.note(WARN_PICTURE_CREATE_FAILED);
                            self.record.fail(*slot);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Clears and lets go of `slot`'s texture, when it has one.
    fn release(&mut self, gpu: &Gpu, slot: TextureSlot) {
        let held = self.textures.get_mut(slot.index() as usize);
        if let Some(texture) = held.and_then(Option::take) {
            self.record.emptied(slot);
            texture.clear_and_release(gpu);
        }
    }

    /// The purge's step: clears and lets go of the textures whose release `pending` still holds, as no
    /// frame drew it, and takes those releases out of `pending`.
    pub(crate) fn release_queued(&mut self, gpu: &Gpu, pending: &mut Vec<TextureUpload>) {
        let queued = self.record.queued_releases(pending);
        for slot in queued.iter() {
            self.release(gpu, slot);
        }
        drop_releases(pending, queued);
    }

    /// Clears and lets go of every texture: the drop's step.
    pub(crate) fn clear_and_release(&mut self, gpu: &Gpu) {
        for texture in self.textures.iter_mut().filter_map(Option::take) {
            texture.clear_and_release(gpu);
        }
    }
}

/// A texture of `size` holding `pixels` (tightly packed rows of 4-byte texels, which the plan
/// checked), or `None` when Direct3D makes none.
fn picture_texture(gpu: &Gpu, size: [u32; 2], pixels: &[u8]) -> Option<Sampled> {
    #[cfg(test)]
    if super::tests::refuses_picture_creates() {
        return None;
    }
    let desc = texture_desc(PICTURE_FORMAT, size, SAMPLED_BIND, false);
    let data = D3D11_SUBRESOURCE_DATA {
        pSysMem: pixels.as_ptr().cast(),
        SysMemPitch: size[0] * PICTURE_TEXEL_BYTES,
        SysMemSlicePitch: 0,
    };
    let mut texture = None;
    // SAFETY: `pixels` holds `height` rows of `width * 4` bytes (the picture plan refuses a create of
    // another length), which Direct3D copies before the call returns; the description, the data and
    // the out pointer outlive the call.
    unsafe {
        gpu.device
            .CreateTexture2D(&desc, Some(&data), Some(&mut texture))
    }
    .ok()?;
    Sampled::of(gpu, texture?, size).ok()
}
