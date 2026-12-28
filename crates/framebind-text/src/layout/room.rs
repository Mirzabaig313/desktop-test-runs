//! Remembers the glyphs and icons that an atlas had no room for, so that they are not rasterised in
//! every frame, and decides when to try them again.
//!
//! Under a frame's budget ([`TextPainter::begin_frame`]) that is only after the atlas was packed
//! again, which the frame after a refusal does first ([`GlyphAtlas::make_room`]) if it can gain
//! room. Without a budget it is after a number of frames.

use crate::atlas::{AtlasKey, Bitmap, GlyphAtlas};

use super::{MAX_GREY_ATLAS_PX, TextPainter};

/// Frames that a refused colour glyph, or one too big for any atlas, waits before it is tried
/// again, unless its atlas repacks first. For frames without a budget.
pub(super) const UNPACKABLE_RETRY_FRAMES: u64 = 60;

/// The same for a grey glyph, which is cheap to rasterise again.
const GREY_RETRY_FRAMES: u64 = 2;

/// A grey glyph of more pixels than this, a sixteenth of the largest atlas, waits
/// [`UNPACKABLE_RETRY_FRAMES`].
const GREY_RETRY_PIXELS: u64 = (MAX_GREY_ATLAS_PX as u64 * MAX_GREY_ATLAS_PX as u64) / 16;

/// Entries remembered whatever their age. A longer list drops those that neither this frame nor the
/// one before asked for, each time it has doubled. Those on screen must stay, or each frame would
/// spend its budget on rasterising them again.
pub(super) const UNPACKABLE_KEPT: usize = 1024;

/// A glyph or an icon that did not fit. `frame` and `generation` are the atlas's when it was tried.
#[derive(Clone, Copy)]
pub(super) struct Unpackable {
    pub(super) frame: u64,
    /// The last frame that asked for it.
    asked: u64,
    /// Frames to wait before trying again, without a budget.
    retry: u64,
    pub(super) color: bool,
    generation: u64,
    /// It fits no atlas, however empty.
    pub(super) is_too_big: bool,
    /// Its line is left out until the next frame shows whether room comes.
    pub(super) holds_line: bool,
}

impl Unpackable {
    /// A glyph or an icon that is cheap to rasterise again.
    pub(super) fn small(color: bool) -> Self {
        Unpackable {
            frame: 0,
            asked: 0,
            retry: if color {
                UNPACKABLE_RETRY_FRAMES
            } else {
                GREY_RETRY_FRAMES
            },
            color,
            generation: 0,
            is_too_big: false,
            holds_line: false,
        }
    }

    pub(super) fn too_big(color: bool) -> Self {
        Unpackable {
            retry: UNPACKABLE_RETRY_FRAMES,
            is_too_big: true,
            ..Unpackable::small(color)
        }
    }

    /// Whether it was tried before its atlas had this generation.
    pub(super) fn is_before(&self, generation: u64) -> bool {
        self.generation < generation
    }

    /// What to remember when `atlas` does not take `bitmap`.
    pub(super) fn of(atlas: &GlyphAtlas, bitmap: &Bitmap) -> Self {
        let color = atlas.bytes_per_pixel() == 4;
        if !atlas.can_hold(bitmap.w, bitmap.h) {
            return Unpackable::too_big(color);
        }
        let small = Unpackable::small(color);
        if u64::from(bitmap.w) * u64::from(bitmap.h) > GREY_RETRY_PIXELS {
            return Unpackable {
                retry: UNPACKABLE_RETRY_FRAMES,
                ..small
            };
        }
        small
    }
}

/// What is known of the room for a glyph or an icon that is not in its atlas.
#[derive(Clone, Copy)]
pub(super) enum Room {
    Untried,
    /// There was none, and none has come since.
    NoneSince(Unpackable),
    /// There was none, and some may have come. Try it again.
    MayHaveCome(Unpackable),
}

impl TextPainter {
    pub(super) fn atlas_of(&self, color: bool) -> Option<&GlyphAtlas> {
        if color {
            self.color_atlas.as_ref()
        } else {
            Some(&self.atlas)
        }
    }

    /// The room for `key`, which is in neither atlas.
    pub(super) fn room_for(&mut self, key: impl Into<AtlasKey>) -> Room {
        let frame = self.atlas.frame();
        let Some(kept) = self.unpackable.get_mut(&key.into()) else {
            return Room::Untried;
        };
        kept.asked = frame;
        let refused = *kept;
        let atlas = self.atlas_of(refused.color);
        let is_same = atlas.map_or(0, GlyphAtlas::generation) == refused.generation;
        let may_have_come = if !self.frame_work.is_bounded() {
            !is_same || frame >= refused.frame + refused.retry
        } else {
            !refused.is_too_big && !is_same
        };
        if may_have_come {
            Room::MayHaveCome(refused)
        } else {
            Room::NoneSince(refused)
        }
    }

    pub(super) fn remember_unpackable(&mut self, key: impl Into<AtlasKey>, refused: Unpackable) {
        let frame = self.atlas.frame();
        if self.unpackable.len() >= self.unpackable_bound {
            self.unpackable.retain(|_, kept| kept.asked + 1 >= frame);
            self.unpackable_bound = UNPACKABLE_KEPT.max(2 * self.unpackable.len());
        }
        let generation = self
            .atlas_of(refused.color)
            .map_or(0, GlyphAtlas::generation);
        let refused = Unpackable {
            frame,
            asked: frame,
            generation,
            ..refused
        };
        self.unpackable.insert(key.into(), refused);
    }
}
