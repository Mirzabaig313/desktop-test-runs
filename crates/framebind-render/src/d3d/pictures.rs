//! The picture slots: one `R8G8B8A8_UNORM` texture for each. The twin of `metal/pictures.rs`.
//!
//! A texture is made with the picture's pixels as its initial data, so what the memory held before
//! is never drawn. When Direct3D makes no texture, the slot is marked failed with a warning and the
//! frame goes on. A released texture is cleared before it is freed.
//!
//! A picture can be secret: nothing here prints a texel, a size or a slot.

use windows::Win32::Graphics::Direct3D11::{D3D11_SUBRESOURCE_DATA, ID3D11ShaderResourceView};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM};

use super::atlas::{SAMPLED_BIND, Sampled};
use super::device::Gpu;
use super::output::texture_desc;
use crate::backend::{MAX_PICTURE_TEXTURES, PictureUpload, SlotSet, TextureSlot, TextureUpload};
use crate::picture_plan::{PictureRecord, WARN_PICTURE_CREATE_FAILED, drop_releases};
use crate::warnings::WarningLog;

/// The bytes are sRGB-encoded. The shader decodes them, not the load.
const PICTURE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;

const PICTURE_TEXEL_BYTES: u32 = 4;

pub(crate) struct Pictures {
    record: PictureRecord,
    /// One entry for each slot.
    textures: Vec<Option<Sampled>>,
}

impl Pictures {
    pub(crate) fn new() -> Pictures {
        Pictures {
            record: PictureRecord::default(),
            textures: (0..MAX_PICTURE_TEXTURES).map(|_| None).collect(),
        }
    }

    pub(crate) fn record(&mut self) -> &mut PictureRecord {
        &mut self.record
    }

    /// The slots a draw can bind.
    pub(crate) fn held(&self) -> SlotSet {
        self.record.held()
    }

    /// The view of `slot`'s texture and its width and height.
    pub(crate) fn view(&self, slot: TextureSlot) -> Option<(&ID3D11ShaderResourceView, [u32; 2])> {
        let texture = self.textures.get(slot.index() as usize)?.as_ref()?;
        Some((&texture.view, texture.size))
    }

    /// Carries out the picture steps in order.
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
                    // The plan refuses a create into a filled slot. Should one get here, its
                    // texture is still cleared.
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

    fn release(&mut self, gpu: &Gpu, slot: TextureSlot) {
        let held = self.textures.get_mut(slot.index() as usize);
        if let Some(texture) = held.and_then(Option::take) {
            self.record.emptied(slot);
            texture.clear_and_release(gpu);
        }
    }

    /// Clears and frees the textures whose release no frame drew, and takes those releases out of
    /// `pending`.
    pub(crate) fn release_queued(&mut self, gpu: &Gpu, pending: &mut Vec<TextureUpload>) {
        let queued = self.record.queued_releases(pending);
        for slot in queued.iter() {
            self.release(gpu, slot);
        }
        drop_releases(pending, queued);
    }

    pub(crate) fn clear_and_release(&mut self, gpu: &Gpu) {
        for texture in self.textures.iter_mut().filter_map(Option::take) {
            texture.clear_and_release(gpu);
        }
    }
}

/// `pixels` are tightly packed rows. `None` when Direct3D makes no texture.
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
    // SAFETY: the picture plan has checked that `pixels` holds `height` rows of `width * 4` bytes.
    // Direct3D copies them before the call returns, and the pointers outlive it.
    unsafe {
        gpu.device
            .CreateTexture2D(&desc, Some(&data), Some(&mut texture))
    }
    .ok()?;
    Sampled::of(gpu, texture?, size).ok()
}
