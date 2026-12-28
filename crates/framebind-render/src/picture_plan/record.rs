//! What a backend knows of its picture slots, apart from the textures.

use super::{PicturePlan, PictureStamps, StampBook};
use crate::backend::{PictureUpload, SlotSet, TextureSlot, TextureUpload};
use crate::draw_plan::PlannedFrame;

/// The state of a backend's picture slots. The backend reports each change of a texture with
/// [`Self::filled`], [`Self::emptied`] and [`Self::fail`].
#[derive(Debug, Default)]
pub(crate) struct PictureRecord {
    plan: PicturePlan,
    /// The slots that hold a texture.
    live: SlotSet,
    /// The slots emptied by a release, with no create since. A picture of one draws nothing, which
    /// is no failure: a purge draws the last scene after the releases.
    released: SlotSet,
    /// The slots marked failed since the last [`PictureRecord::take_failed`].
    failed: SlotSet,
    stamps: StampBook,
}

impl PictureRecord {
    /// Checks and appends `new` ([`PicturePlan::queue`]).
    pub(crate) fn queue(
        &mut self,
        pending: &mut Vec<TextureUpload>,
        new: Vec<TextureUpload>,
        warn: &mut impl FnMut(&'static str),
    ) {
        for step in &new {
            if let TextureUpload::Picture(PictureUpload::Create { slot, .. }) = step {
                self.released.remove(*slot);
            }
        }
        self.plan.queue(pending, new, warn);
    }

    /// [`Self::queue`], then drops atlas steps that no longer matter
    /// ([`crate::upload_plan::queue_uploads`]). `max_side` is the device's limit for a 2D texture.
    pub(crate) fn queue_with_atlases(
        &mut self,
        pending: &mut Vec<TextureUpload>,
        new: Vec<TextureUpload>,
        max_side: u32,
        warn: &mut impl FnMut(&'static str),
    ) {
        self.queue(pending, new, warn);
        crate::upload_plan::queue_uploads(pending, Vec::new(), max_side);
    }

    /// The slots that hold a texture.
    pub(crate) fn held(&self) -> SlotSet {
        self.live
    }

    /// `slot` got a texture.
    pub(crate) fn filled(&mut self, slot: TextureSlot) {
        self.live.insert(slot);
        self.released.remove(slot);
        self.stamps.filled(slot);
    }

    /// A release freed the texture of `slot`.
    pub(crate) fn emptied(&mut self, slot: TextureSlot) {
        self.live.remove(slot);
        self.released.insert(slot);
        self.stamps.emptied(slot);
    }

    /// The pictures in the slots once `steps` are carried out.
    pub(crate) fn stamps_after(&self, steps: &[TextureUpload]) -> PictureStamps {
        self.stamps.after(steps)
    }

    /// Marks `slot` failed. It must hold no texture.
    pub(crate) fn fail(&mut self, slot: TextureSlot) {
        self.failed.insert(slot);
        self.released.remove(slot);
        self.plan.forget(slot);
        self.stamps.refused(slot);
    }

    /// Marks the slots failed that a frame wanted to draw but that have no texture. Returns the
    /// warning for them, if any. Released slots do not count.
    pub(crate) fn note_planned(&mut self, planned: PlannedFrame) -> Option<&'static str> {
        let mut missing = false;
        for slot in planned.missing_pictures.iter() {
            if !self.released.contains(slot) {
                self.fail(slot);
                missing = true;
            }
        }
        // The set is also empty when the only missing slot is out of range.
        let past_the_bound = planned.missing_pictures.is_empty();
        planned.warning().filter(|_| missing || past_the_bound)
    }

    /// Takes the slots marked failed since the last call, those the plan refused included.
    pub(crate) fn take_failed(&mut self) -> SlotSet {
        let mut failed = std::mem::take(&mut self.failed);
        for slot in self.plan.take_failed().iter() {
            failed.insert(slot);
        }
        failed
    }

    /// The slots that hold a texture but whose release is still in `pending`.
    pub(crate) fn queued_releases(&self, pending: &[TextureUpload]) -> SlotSet {
        let mut queued = SlotSet::new();
        for step in pending {
            if let TextureUpload::Picture(PictureUpload::Release { slot }) = step
                && self.live.contains(*slot)
            {
                queued.insert(*slot);
            }
        }
        queued
    }
}

/// Removes the releases of `slots` from `pending`, after a purge carried them out.
pub(crate) fn drop_releases(pending: &mut Vec<TextureUpload>, slots: SlotSet) {
    pending.retain(|step| {
        !matches!(step, TextureUpload::Picture(PictureUpload::Release { slot })
            if slots.contains(*slot))
    });
}
