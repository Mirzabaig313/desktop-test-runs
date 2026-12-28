//! A CPU texture for each picture slot, fed with the backend's uploads through the backend's own
//! picture plan, and the drawing of a picture in each routing.

use std::mem;

use super::coordinates::{self, Coordinates};
use super::raster::{for_each_covered_within, for_each_fragment};
use super::shaders::{PictureVarying, picture_fs_main, picture_shade, picture_vs_main};
use super::target::Target;
use super::{ReferenceAtlases, rect_of};
use crate::backend::{MAX_PICTURE_TEXTURES, PictureUpload, TextureSlot, TextureUpload, wipe_vec};
use crate::clip::snap_clip;
use crate::instances::PictureInstance;
#[cfg(any(test, feature = "glass"))]
use crate::picture_plan::PictureStamps;
use crate::picture_plan::{PicturePlan, StampBook};
use crate::scene::Scene;

/// The two colour forms, shared with the backends: the reference draws form U unless a test asks
/// for form S.
pub(crate) use crate::shaders::PictureForm;

/// One slot's texels: premultiplied, sRGB-encoded RGBA. A picture is the user's content, so they
/// are wiped when they go.
pub(crate) struct PictureTexture {
    width: u32,
    height: u32,
    texels: Vec<u8>,
}

impl PictureTexture {
    pub(crate) fn size(&self) -> [f32; 2] {
        [self.width as f32, self.height as f32]
    }

    /// # Panics
    ///
    /// When `(x, y)` is outside the texture.
    pub(crate) fn texel(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(
            x < self.width && y < self.height,
            "a texel outside the texture"
        );
        let at = 4 * (y as usize * self.width as usize + x as usize);
        [0, 1, 2, 3].map(|c| self.texels[at + c])
    }
}

impl Drop for PictureTexture {
    fn drop(&mut self) {
        wipe_vec(&mut self.texels);
    }
}

/// The picture slots, with the plan that checks their steps across frames.
pub(crate) struct ReferencePictures {
    plan: PicturePlan,
    /// One entry for each slot.
    textures: Vec<Option<PictureTexture>>,
    stamps: StampBook,
    form: PictureForm,
}

impl Default for ReferencePictures {
    fn default() -> Self {
        Self {
            plan: PicturePlan::default(),
            textures: (0..MAX_PICTURE_TEXTURES).map(|_| None).collect(),
            stamps: StampBook::default(),
            form: PictureForm::default(),
        }
    }
}

impl ReferencePictures {
    /// Applies the picture steps of one frame's uploads. They are borrowed, so each is copied once,
    /// and the pixels of a copy move into the slot.
    pub(crate) fn apply(&mut self, uploads: &[TextureUpload]) {
        let steps: Vec<TextureUpload> = uploads.iter().filter_map(picture_step_copy).collect();
        if steps.is_empty() {
            return;
        }
        let mut kept = Vec::new();
        // The plan's own tests hold its warnings.
        self.plan.queue(&mut kept, steps, &mut |_| {});
        for step in &mut kept {
            if let TextureUpload::Picture(step) = step {
                self.apply_step(step);
            }
        }
    }

    fn apply_step(&mut self, step: &mut PictureUpload) {
        match step {
            PictureUpload::Create {
                slot,
                width,
                height,
                pixels,
                ..
            } => {
                self.textures[slot.index() as usize] = Some(PictureTexture {
                    width: *width,
                    height: *height,
                    texels: mem::take(pixels),
                });
                self.stamps.filled(*slot);
            }
            PictureUpload::Release { slot } => {
                self.textures[slot.index() as usize] = None;
                self.stamps.emptied(*slot);
            }
        }
    }

    pub(crate) fn texture(&self, slot: TextureSlot) -> Option<&PictureTexture> {
        self.textures.get(slot.index() as usize)?.as_ref()
    }

    #[cfg(any(test, feature = "glass"))]
    pub(crate) fn stamps(&self) -> &PictureStamps {
        self.stamps.now()
    }

    pub(crate) fn count(&self) -> usize {
        self.textures.iter().filter(|t| t.is_some()).count()
    }

    pub(crate) fn form(&self) -> PictureForm {
        self.form
    }

    /// Draws the pictures in `form` from now on.
    #[cfg(test)]
    pub(crate) fn set_form(&mut self, form: PictureForm) {
        self.form = form;
    }
}

/// `None` for an atlas step.
fn picture_step_copy(step: &TextureUpload) -> Option<TextureUpload> {
    let TextureUpload::Picture(step) = step else {
        return None;
    };
    Some(TextureUpload::Picture(match step {
        PictureUpload::Create {
            slot,
            width,
            height,
            opaque,
            pixels,
        } => PictureUpload::Create {
            slot: *slot,
            width: *width,
            height: *height,
            opaque: *opaque,
            pixels: pixels.clone(),
        },
        PictureUpload::Release { slot } => PictureUpload::Release { slot: *slot },
    }))
}

/// `None` while the picture's slot has no texture. It then draws nothing, as in a backend.
fn shading<'a>(
    scene: &Scene,
    (i, picture): (usize, &PictureInstance),
    atlases: &'a ReferenceAtlases,
) -> Option<(PictureVarying, &'a PictureTexture)> {
    let pictures = &atlases.pictures;
    let texture = pictures.texture(scene.pictures[i].item.texture)?;
    Some((
        picture_vs_main(picture, texture.size(), pictures.form()),
        texture,
    ))
}

/// Draws picture `i` of `scene` (`at`) with the clip tested per pixel.
pub(super) fn draw(
    target: &mut Target,
    scene: &Scene,
    at: (usize, &PictureInstance),
    atlases: &ReferenceAtlases,
    coordinates: Coordinates,
) {
    let Some((varying, texture)) = shading(scene, at, atlases) else {
        return;
    };
    let rect = rect_of(at.1.bounds);
    if let Coordinates::Interpolated = coordinates {
        coordinates::draw_picture(target, &varying, rect, texture);
        return;
    }
    let (size, pass) = (target.size(), target.pass());
    for_each_fragment(rect, size, pass, |x, y, position| {
        if let Some(color) = picture_fs_main(&varying, position, texture) {
            target.write(x, y, color, false);
        }
    });
}

/// Draws picture `i` of `scene` (`at`) cut to its snapped clip, with no clip test.
pub(super) fn draw_clamped(
    target: &mut Target,
    scene: &Scene,
    at: (usize, &PictureInstance),
    atlases: &ReferenceAtlases,
) {
    let Some((varying, texture)) = shading(scene, at, atlases) else {
        return;
    };
    let clip = snap_clip(at.1.clip, target.size());
    let rect = rect_of(at.1.bounds);
    for_each_covered_within(rect, target.size(), clip, |x, y, centre| {
        let (local, texel) = (
            varying.position_local(centre),
            varying.position_texel(centre),
        );
        target.write(x, y, picture_shade(&varying, local, texel, texture), false);
    });
}
