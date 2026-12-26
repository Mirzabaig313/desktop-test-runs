//! Pure planning of glyph-atlas uploads: which resize applies, which
//! regions are valid, and where each region's bytes go in staging. Each
//! atlas (grey and color) has its own stream inside one upload list. The
//! picture steps in the same list are `picture_plan`'s to check; this plan
//! passes them over and keeps them.

mod overlap;

use crate::backend::{Atlas, TextureUpload};
use overlap::copy_cuts;

pub(crate) const WARN_REGION_BEFORE_RESIZE: &str = "AtlasRegionBeforeResize";
pub(crate) const WARN_REGION_INVALID: &str = "AtlasRegionInvalid";
pub(crate) const WARN_RESIZE_INVALID: &str = "AtlasResizeInvalid";

/// One validated region and where its bytes go in the staging buffer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CopyRegion<'a> {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub data: &'a [u8],
    pub offset: u64,
}

impl CopyRegion<'_> {
    /// Whether the two write a texel in common.
    fn overlaps(&self, other: &CopyRegion<'_>) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

/// What a batch of uploads amounts to for one atlas texture.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct UploadPlan<'a> {
    /// Recreate the texture with this side before copying.
    pub resize: Option<u32>,
    /// Set every texel of the (possibly new) texture to zero before copying. A new texture
    /// is cleared anyway.
    pub clear: bool,
    /// Regions to copy into the (possibly new) texture, in order. A later one may overlap an
    /// earlier one, so a backend records them by [`UploadPlan::copies`].
    pub regions: Vec<CopyRegion<'a>>,
    /// Where `regions` is cut into copies, in ascending order.
    copy_cuts: Vec<usize>,
    /// End of the last region in staging (the `staging_start` passed in when
    /// there are none).
    pub staging_bytes: u64,
    pub warnings: Vec<&'static str>,
}

impl<'a> UploadPlan<'a> {
    /// The regions, one slice for each copy command. No two regions of a slice overlap: Vulkan
    /// allows no texel to be written by more than one region of a command
    /// (VUID-vkCmdCopyBufferToImage-pRegions-12483). A slice may overlap those before it, so its
    /// writes come after theirs, with a barrier between them where the API needs one.
    pub fn copies(&self) -> impl Iterator<Item = &[CopyRegion<'a>]> {
        let starts = std::iter::once(0).chain(self.copy_cuts.iter().copied());
        let ends = self.copy_cuts.iter().copied().chain([self.regions.len()]);
        starts
            .zip(ends)
            .map(|(start, end)| &self.regions[start..end])
            .filter(|copy| !copy.is_empty())
    }
}

/// An atlas's step without its atlas.
enum Step<'a> {
    Resize(u32),
    Region(u32, u32, u32, u32, &'a [u8]),
    Clear,
}

/// `upload` as an atlas's step, or `None` for a picture step, which the picture plan checks.
fn step(upload: &TextureUpload) -> Option<Step<'_>> {
    match upload {
        TextureUpload::Resize(s) | TextureUpload::ColorResize(s) => Some(Step::Resize(*s)),
        TextureUpload::Region { x, y, w, h, data }
        | TextureUpload::ColorRegion { x, y, w, h, data } => {
            Some(Step::Region(*x, *y, *w, *h, data))
        }
        TextureUpload::Clear | TextureUpload::ColorClear => Some(Step::Clear),
        TextureUpload::Picture(_) => None,
    }
}

/// Appends `new` to the uploads not yet recorded, then drops, for each atlas, everything of
/// that atlas before its last valid resize, and the regions before its last clear:
/// [`plan_uploads`] would discard those steps anyway, and dropping them here keeps the queue
/// bounded while frames are skipped (what follows a resize is what the new texture needs, at
/// most about one atlas of bytes, and the regions since), and lets a wiped atlas's old regions
/// go at once. Picture steps are kept as they are, in order.
pub(crate) fn queue_uploads(
    pending: &mut Vec<TextureUpload>,
    new: Vec<TextureUpload>,
    max_side: u32,
) {
    pending.extend(new);
    let last = |atlas: Atlas, of: &dyn Fn(Step<'_>) -> bool| {
        pending
            .iter()
            .rposition(|u| u.atlas() == Some(atlas) && step(u).is_some_and(of))
    };
    let resize = |s: Step<'_>| matches!(s, Step::Resize(s) if valid_side(s, max_side));
    let clear = |s: Step<'_>| matches!(s, Step::Clear);
    // Per atlas: (the last valid resize, the last clear).
    let marks = [Atlas::Grey, Atlas::Color].map(|a| (last(a, &resize), last(a, &clear)));
    let mut i = 0;
    pending.retain(|u| {
        let at = i;
        i += 1;
        let (Some(atlas), Some(s)) = (u.atlas(), step(u)) else {
            return true;
        };
        let (from, cleared) = match atlas {
            Atlas::Grey => marks[0],
            Atlas::Color => marks[1],
        };
        let overwritten = matches!(s, Step::Region(..)) && cleared.is_some_and(|c| at < c);
        from.is_none_or(|f| at >= f) && !overwritten
    });
}

fn valid_side(side: u32, max_side: u32) -> bool {
    (1..=max_side).contains(&side)
}

/// Reduces `atlas`'s steps in an upload stream to one optional resize, an
/// optional clear, and the regions after both: regions before the last resize
/// target a texture that is about to be replaced (the new one starts as zeros, and
/// the stream sends again what it needs), and regions before the last clear are
/// overwritten by it. Steps of the other atlas and picture steps are skipped. `side` is the
/// current texture side, if any; `max_side` the device's 2D image limit.
/// Regions are placed in staging from `staging_start` on.
pub(crate) fn plan_uploads(
    uploads: &[TextureUpload],
    atlas: Atlas,
    side: Option<u32>,
    max_side: u32,
    staging_start: u64,
) -> UploadPlan<'_> {
    let mut plan = UploadPlan {
        staging_bytes: staging_start,
        ..UploadPlan::default()
    };
    let mut current = side;
    let mut pending: Vec<(u32, u32, u32, u32, &[u8])> = Vec::new();
    let texel = atlas.bytes_per_texel();
    let steps = uploads
        .iter()
        .filter(|u| u.atlas() == Some(atlas))
        .filter_map(step);
    for s in steps {
        match s {
            Step::Resize(s) if valid_side(s, max_side) => {
                current = Some(s);
                plan.resize = Some(s);
                // The new texture is cleared anyway.
                plan.clear = false;
                pending.clear();
            }
            Step::Resize(_) => plan.warnings.push(WARN_RESIZE_INVALID),
            Step::Clear => match current {
                None => plan.warnings.push(WARN_REGION_BEFORE_RESIZE),
                Some(_) => {
                    plan.clear = true;
                    pending.clear();
                }
            },
            Step::Region(x, y, w, h, data) => match current {
                None => plan.warnings.push(WARN_REGION_BEFORE_RESIZE),
                Some(s) if region_fits(x, y, w, h, data.len(), texel, s) => {
                    pending.push((x, y, w, h, data))
                }
                Some(_) => plan.warnings.push(WARN_REGION_INVALID),
            },
        }
    }
    for (x, y, w, h, data) in pending {
        // `vkCmdCopyBufferToImage` wants buffer offsets aligned to 4 bytes and
        // to the texel size, which is 1 or 4.
        let offset = plan.staging_bytes.next_multiple_of(4);
        plan.staging_bytes = offset + data.len() as u64;
        plan.regions.push(CopyRegion {
            x,
            y,
            w,
            h,
            data,
            offset,
        });
    }
    if let Some(side) = current {
        plan.copy_cuts = copy_cuts(&plan.regions, side);
    }
    plan.warnings.dedup();
    plan
}

fn region_fits(x: u32, y: u32, w: u32, h: u32, len: usize, texel: usize, side: u32) -> bool {
    let inside = |o: u32, l: u32| o.checked_add(l).is_some_and(|e| e <= side);
    w > 0
        && h > 0
        && inside(x, w)
        && inside(y, h)
        && (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(texel))
            == Some(len)
}

#[cfg(test)]
mod tests;
