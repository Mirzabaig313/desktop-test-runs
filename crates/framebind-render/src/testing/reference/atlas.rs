//! A CPU copy of each glyph atlas, fed by the same upload stream the backend gets and reduced
//! by the backend's own plan, so a region the backend drops is dropped here too. The picture
//! slots, fed by the same stream, are in `pictures.rs`.

use std::fmt;

use super::pictures::ReferencePictures;
use crate::backend::{Atlas, TextureUpload, wipe};
use crate::upload_plan::plan_uploads;

/// The largest atlas side the copy accepts, in texels; the backend's limit is the device's
/// largest 2D image, and no phone allows more than 16,384.
pub(crate) const MAX_ATLAS_SIDE_PX: u32 = 16_384;

/// One atlas's texels on the CPU. Glyph pixels can show what text was drawn, so they are
/// wiped when the copy is dropped and when a resize replaces them.
pub(crate) struct ReferenceAtlas {
    atlas: Atlas,
    side: Option<u32>,
    texels: Vec<u8>,
}

impl ReferenceAtlas {
    /// An atlas with no texture: a glyph drawn from it draws nothing.
    pub(crate) fn new(atlas: Atlas) -> Self {
        Self {
            atlas,
            side: None,
            texels: Vec::new(),
        }
    }

    /// The texture's side in texels, once a resize made it.
    pub(crate) fn side(&self) -> Option<u32> {
        self.side
    }

    /// Applies this atlas's steps of `uploads`, as the backend does for one frame: the last
    /// valid resize (a new texture of zeros), then a clear, then the regions after both that
    /// fit, in order.
    pub(crate) fn apply(&mut self, uploads: &[TextureUpload]) {
        let plan = plan_uploads(uploads, self.atlas, self.side, MAX_ATLAS_SIDE_PX, 0);
        if let Some(side) = plan.resize {
            wipe(&mut self.texels);
            self.texels = vec![0; self.bytes_for(side)];
            self.side = Some(side);
        }
        if plan.clear {
            self.texels.fill(0);
        }
        let Some(side) = self.side else {
            return;
        };
        let texel = self.atlas.bytes_per_texel();
        for r in plan.regions {
            let row_bytes = r.w as usize * texel;
            for (row, line) in r.data.chunks_exact(row_bytes).enumerate() {
                let start = ((r.y as usize + row) * side as usize + r.x as usize) * texel;
                self.texels[start..start + row_bytes].copy_from_slice(line);
            }
        }
    }

    /// The bytes of texel `(x, y)`: 1 for the grey atlas, 4 (R, G, B, A, straight sRGB) for
    /// the colour atlas.
    ///
    /// # Panics
    ///
    /// When the atlas has no texture or `(x, y)` is outside it: the caller clamps to the side.
    pub(crate) fn texel(&self, x: u32, y: u32) -> &[u8] {
        let side = self.side.expect("texel read from an atlas with no texture");
        let texel = self.atlas.bytes_per_texel();
        let start = (y as usize * side as usize + x as usize) * texel;
        &self.texels[start..start + texel]
    }

    fn bytes_for(&self, side: u32) -> usize {
        side as usize * side as usize * self.atlas.bytes_per_texel()
    }
}

impl Drop for ReferenceAtlas {
    fn drop(&mut self) {
        wipe(&mut self.texels);
    }
}

/// The two glyph atlases and the picture slots a frame samples, kept on the CPU for
/// [`render`](super::render). Feed them the upload stream the renderer would get
/// ([`Self::apply`], for each frame and in order): a glyph reads coverage 0 until its atlas has
/// a texture, and a picture draws nothing while its slot has none, so a render with atlases fed
/// by nothing draws no glyph and no picture. The texels are wiped when the atlases are dropped,
/// when a resize replaces an atlas's and when a release frees a slot's. Its `Debug` prints the
/// sides and the count of slots with a texture only.
pub struct ReferenceAtlases {
    /// The grey (coverage) atlas.
    pub(crate) grey: ReferenceAtlas,
    /// The colour atlas.
    pub(crate) color: ReferenceAtlas,
    /// The picture slots.
    pub(crate) pictures: ReferencePictures,
}

impl fmt::Debug for ReferenceAtlases {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReferenceAtlases")
            .field("grey_side", &self.grey.side())
            .field("color_side", &self.color.side())
            .field("pictures", &self.pictures.count())
            .finish()
    }
}

impl Default for ReferenceAtlases {
    fn default() -> Self {
        Self::new()
    }
}

impl ReferenceAtlases {
    /// Both atlases and every picture slot with no texture.
    pub fn new() -> Self {
        Self {
            grey: ReferenceAtlas::new(Atlas::Grey),
            color: ReferenceAtlas::new(Atlas::Color),
            pictures: ReferencePictures::default(),
        }
    }

    /// Applies `uploads`, the steps of one frame's upload list, to the atlas or picture slot
    /// each targets: for each atlas the last valid resize, then a clear, then the regions that
    /// fit, in order, as the backend does; the picture steps in order, each checked by the
    /// backend's picture plan. A step the backend would drop is dropped here. A picture create's
    /// pixels are copied once, into the slot's texture.
    pub fn apply(&mut self, uploads: &[TextureUpload]) {
        self.grey.apply(uploads);
        self.color.apply(uploads);
        self.pictures.apply(uploads);
    }
}
