//! What a backend knows of its picture slots besides their textures, the same for each backend:
//! which slots hold one, which a release emptied, and which failed.

use super::{PicturePlan, PictureStamps, StampBook};
use crate::backend::{PictureUpload, SlotSet, TextureSlot, TextureUpload};
use crate::draw_plan::PlannedFrame;

/// The slots of one backend: the plan that checks their steps, and the sets the backend's texture
/// table keeps right through [`PictureRecord::filled`], [`PictureRecord::emptied`] and
/// [`PictureRecord::fail`].
#[derive(Debug, Default)]
pub(crate) struct PictureRecord {
    plan: PicturePlan,
    /// The slots that hold a texture.
    live: SlotSet,
    /// The slots whose texture a release freed, with no create queued since: a picture drawn of
    /// one draws nothing and is no failure (the purge's present draws the kept scene after the
    /// releases).
    released: SlotSet,
    /// The slots marked failed since the last [`PictureRecord::take_failed`].
    failed: SlotSet,
    stamps: StampBook,
}

impl PictureRecord {
    /// Checks `new`'s picture steps through the plan and appends them to `pending`
    /// ([`PicturePlan::queue`]). A slot a create names is no longer counted released, whether the
    /// create is kept or refused: from now on a picture of it with no texture is missing.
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

    /// [`Self::queue`], then the atlases' steps trimmed as `upload_plan::queue_uploads` trims
    /// them (it takes no new step: `new` is queued already): what a backend does with each frame's
    /// uploads and a purge's. `max_side` is the device's 2D texture limit.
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

    /// The slots that hold a texture a draw can bind.
    pub(crate) fn held(&self) -> SlotSet {
        self.live
    }

    /// `slot` holds a texture from now on.
    pub(crate) fn filled(&mut self, slot: TextureSlot) {
        self.live.insert(slot);
        self.released.remove(slot);
        self.stamps.filled(slot);
    }

    /// A release took `slot`'s texture.
    pub(crate) fn emptied(&mut self, slot: TextureSlot) {
        self.live.remove(slot);
        self.released.insert(slot);
        self.stamps.emptied(slot);
    }

    /// The number of the picture in each slot once `steps`, the frame's queue, are carried out.
    pub(crate) fn stamps_after(&self, steps: &[TextureUpload]) -> PictureStamps {
        self.stamps.after(steps)
    }

    /// Marks `slot`, which holds no texture, failed and takes it out of the plan.
    pub(crate) fn fail(&mut self, slot: TextureSlot) {
        self.failed.insert(slot);
        self.released.remove(slot);
        self.plan.forget(slot);
        self.stamps.refused(slot);
    }

    /// What the app frame's draw plan found: the slots it drew nothing for that were never
    /// created, or whose create failed, are marked failed and taken out of the plan (the image
    /// cache takes a failed slot back with no release), and the frame's one `PictureMissing` is
    /// returned. A slot a release freed is not missing: its picture draws nothing, as the wipe
    /// that released it means. A picture of a slot past the bound has no place in the set and
    /// warns too.
    pub(crate) fn note_planned(&mut self, planned: PlannedFrame) -> Option<&'static str> {
        let mut missing = false;
        for slot in planned.missing_pictures.iter() {
            if !self.released.contains(slot) {
                self.fail(slot);
                missing = true;
            }
        }
        // With no slot in the set, the plan's warning is for a slot past the bound.
        let past_the_bound = planned.missing_pictures.is_empty();
        planned.warning().filter(|_| missing || past_the_bound)
    }

    /// The slots marked failed since the last call: the plan's refused creates, the creates the
    /// GPU refused and the slots a frame drew nothing for.
    pub(crate) fn take_failed(&mut self) -> SlotSet {
        let mut failed = std::mem::take(&mut self.failed);
        for slot in self.plan.take_failed().iter() {
            failed.insert(slot);
        }
        failed
    }

    /// The slots that hold a texture and whose release `pending` still holds: no frame drew it.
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

/// Takes the releases of `slots` out of `pending`: a purge carried them out.
pub(crate) fn drop_releases(pending: &mut Vec<TextureUpload>, slots: SlotSet) {
    pending.retain(|step| {
        !matches!(step, TextureUpload::Picture(PictureUpload::Release { slot })
            if slots.contains(*slot))
    });
}
