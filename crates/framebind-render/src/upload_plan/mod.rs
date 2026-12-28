//! Plans the uploads of the glyph atlases: which resize applies, which regions are valid, and where
//! their bytes go in the staging buffer. Picture steps in the same list belong to `picture_plan`
//! and are left alone.

mod overlap;

use crate::backend::{Atlas, TextureUpload};
use overlap::copy_cuts;

pub(crate) const WARN_REGION_BEFORE_RESIZE: &str = "AtlasRegionBeforeResize";
pub(crate) const WARN_REGION_INVALID: &str = "AtlasRegionInvalid";
pub(crate) const WARN_RESIZE_INVALID: &str = "AtlasResizeInvalid";

/// A valid region, with the offset of its bytes in the staging buffer.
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
    /// Whether they share a texel.
    fn overlaps(&self, other: &CopyRegion<'_>) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

/// The uploads of one atlas in a frame.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct UploadPlan<'a> {
    /// Create the texture anew with this side first.
    pub resize: Option<u32>,
    /// Zero the texture before copying. A new texture is always zeroed.
    pub clear: bool,
    /// The regions, in order. Use [`UploadPlan::copies`], since a later one may overlap an earlier
    /// one.
    pub regions: Vec<CopyRegion<'a>>,
    /// The indices where a new copy command starts.
    copy_cuts: Vec<usize>,
    /// The end of the last region in the staging buffer.
    pub staging_bytes: u64,
    pub warnings: Vec<&'static str>,
}

impl<'a> UploadPlan<'a> {
    /// The regions of each copy command. Within a command none overlap, as Vulkan requires
    /// (VUID-vkCmdCopyBufferToImage-pRegions-12483). A command may overlap an earlier one, so it
    /// needs a barrier before it.
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "Metal writes the regions one by one, and iOS builds no other backend"
        )
    )]
    pub fn copies(&self) -> impl Iterator<Item = &[CopyRegion<'a>]> {
        let starts = std::iter::once(0).chain(self.copy_cuts.iter().copied());
        let ends = self.copy_cuts.iter().copied().chain([self.regions.len()]);
        starts
            .zip(ends)
            .map(|(start, end)| &self.regions[start..end])
            .filter(|copy| !copy.is_empty())
    }
}

/// A step for either atlas.
enum Step<'a> {
    Resize(u32),
    Region(u32, u32, u32, u32, &'a [u8]),
    Clear,
}

/// `None` for a picture step.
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

/// Appends `new`, then drops the steps of each atlas that a later resize or clear makes useless.
/// That bounds the queue while frames are skipped, and frees the glyphs of a wiped atlas at once.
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
    // `(last valid resize, last clear)` per atlas.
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

/// Reduces the steps of `atlas` to one resize, one clear and the regions after them.
///
/// `side` is the current side of the texture, `max_side` the device's limit, and `staging_start`
/// the first free offset in the staging buffer.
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
                // A new texture is zeroed anyway.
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
        // Vulkan wants offsets that are multiples of 4 and of the texel size, which is 1 or 4.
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
