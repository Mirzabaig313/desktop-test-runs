//! A CPU copy of each glyph atlas, fed with the backend's uploads through the backend's own plan,
//! so a step the backend drops is dropped here too.

use std::fmt;

use super::pictures::ReferencePictures;
use crate::backend::{Atlas, TextureUpload, wipe};
use crate::upload_plan::plan_uploads;

/// No phone's largest 2D image is larger.
pub(crate) const MAX_ATLAS_SIDE_PX: u32 = 16_384;

/// One atlas's texels. They can show what text was drawn, so they are wiped when they go.
pub(crate) struct ReferenceAtlas {
    atlas: Atlas,
    side: Option<u32>,
    texels: Vec<u8>,
}

impl ReferenceAtlas {
    pub(crate) fn new(atlas: Atlas) -> Self {
        Self {
            atlas,
            side: None,
            texels: Vec::new(),
        }
    }

    /// `None` before the first resize.
    pub(crate) fn side(&self) -> Option<u32> {
        self.side
    }

    /// Applies this atlas's steps of one frame.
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

    /// The bytes of a texel: 1 for the grey atlas, 4 (R, G, B, A, straight sRGB) for the colour
    /// one.
    ///
    /// # Panics
    ///
    /// When the atlas has no texture or `(x, y)` is outside it.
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

/// The glyph atlases and picture slots that [`render`](super::render) samples. Feed them each
/// frame's uploads, in order, with [`Self::apply`]. A glyph or a picture draws nothing while its
/// atlas or slot has no texture. The texels are wiped when they go, and `Debug` prints sizes only.
pub struct ReferenceAtlases {
    pub(crate) grey: ReferenceAtlas,
    pub(crate) color: ReferenceAtlas,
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
    /// Atlases and picture slots with no texture.
    pub fn new() -> Self {
        Self {
            grey: ReferenceAtlas::new(Atlas::Grey),
            color: ReferenceAtlas::new(Atlas::Color),
            pictures: ReferencePictures::default(),
        }
    }

    /// Applies the upload list of one frame, as a backend does. A step a backend would drop is
    /// dropped here too.
    pub fn apply(&mut self, uploads: &[TextureUpload]) {
        self.grey.apply(uploads);
        self.color.apply(uploads);
        self.pictures.apply(uploads);
    }
}
