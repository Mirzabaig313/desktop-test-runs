//! The picture plan: checks every picture step of an upload stream before a backend sees it,
//! the same plan for each backend. A refused step goes at once, its pixels wiped as it drops;
//! what is left in the queue is valid, in the order it came, for a backend to apply as it is.
//!
//! The checks run when steps are queued, not when they are drawn, so the bound on the pixel
//! bytes waiting covers the creates of skipped frames and of replaced packets alike: both reach
//! the backend's queue of the steps that wait to be drawn. A replaced packet's creates count
//! once the render thread takes the packet; before that, a create the host took whose picture
//! the image cache then released stays in the render thread's inbox with no byte bound. A
//! backend calls
//! [`PicturePlan::queue`] with the new steps, then `upload_plan::queue_uploads` with none to
//! trim the atlases' steps, which [`PictureRecord::queue_with_atlases`] does in one call.
//!
//! `record.rs` keeps what a backend knows of its slots, `stamps/` the number of the picture in each, and
//! `copies.rs` places the creates' pixels in the frame's staging buffer.

use std::mem;

mod copies;
mod record;
mod stamps;

pub(crate) use self::copies::{PictureCopies, picture_copies};
pub(crate) use self::record::{PictureRecord, drop_releases};
pub(crate) use self::stamps::{PictureStamps, StampBook};

use crate::backend::{
    MAX_PENDING_PICTURE_BYTES, MAX_PICTURE_SIDE_PX, PictureUpload, SlotSet, TextureSlot,
    TextureUpload,
};

/// Reported for a refused picture step: a slot that does not exist, a create into a slot that
/// holds a picture, a side of 0 or past `MAX_PICTURE_SIDE_PX`, pixels of the wrong length, or a
/// release of a slot that holds none.
pub(crate) const WARN_PICTURE_UPLOAD_INVALID: &str = "PictureUploadInvalid";
/// Reported for a create refused because the waiting pixel bytes would pass
/// `MAX_PENDING_PICTURE_BYTES`.
pub(crate) const WARN_PICTURE_PENDING_FULL: &str = "PicturePendingFull";
/// Counted for a picture create whose texture the device could not give: the slot holds no
/// texture and is marked failed.
pub(crate) const WARN_PICTURE_CREATE_FAILED: &str = "PictureCreateFailed";

/// What the plan knows of the slots between frames.
#[derive(Debug, Default)]
pub(crate) struct PicturePlan {
    /// The slots that hold a picture once every step queued so far applies.
    used: SlotSet,
    /// The slots whose create was refused since the last [`PicturePlan::take_failed`].
    failed: SlotSet,
}

/// What becomes of one picture step.
enum Verdict {
    /// It stays in the queue; a create adds its pixel bytes to the waiting ones.
    Keep { bytes: usize },
    /// It goes, with this warning.
    Refuse(&'static str),
    /// It goes, and so does the create at this index of the queue, which it undoes.
    Cancel(usize),
}

impl PicturePlan {
    /// Appends `new` to `pending`, the steps that wait to be drawn, checking each picture step in
    /// order against the slots as the steps before it leave them. A refused step is dropped (a
    /// create's pixels are wiped), `warn` is called with its warning, and a refused create's slot
    /// is marked failed when the slot exists. A release of a slot whose last step in `pending` is a
    /// create cancels both. The atlases' steps pass unchecked.
    pub(crate) fn queue(
        &mut self,
        pending: &mut Vec<TextureUpload>,
        new: Vec<TextureUpload>,
        warn: &mut impl FnMut(&'static str),
    ) {
        let mut waiting = pending.iter().map(create_bytes).sum::<usize>();
        let mut i = pending.len();
        pending.extend(new);
        while i < pending.len() {
            let TextureUpload::Picture(step) = &pending[i] else {
                i += 1;
                continue;
            };
            match self.check(step, &pending[..i], waiting) {
                Verdict::Keep { bytes } => {
                    waiting += bytes;
                    i += 1;
                }
                Verdict::Refuse(kind) => {
                    warn(kind);
                    drop(pending.remove(i));
                }
                Verdict::Cancel(create) => {
                    waiting -= create_bytes(&pending[create]);
                    drop(pending.remove(i));
                    drop(pending.remove(create));
                    i -= 1;
                }
            }
        }
    }

    /// The slots whose create was refused since the last call, for the frame's statistics.
    pub(crate) fn take_failed(&mut self) -> SlotSet {
        mem::take(&mut self.failed)
    }

    /// Counts `slot` as holding no picture from now on: the backend holds no texture for it (its
    /// create failed on the GPU, or a picture of it drew nothing) and reports it failed, and the
    /// image cache takes a failed slot back with no release. A later create into it is accepted.
    pub(crate) fn forget(&mut self, slot: TextureSlot) {
        self.used.remove(slot);
    }

    /// Decides `step`, which follows `earlier` in the queue, with `waiting` pixel bytes of
    /// creates queued, and records what it does to the slots.
    fn check(
        &mut self,
        step: &PictureUpload,
        earlier: &[TextureUpload],
        waiting: usize,
    ) -> Verdict {
        match step {
            PictureUpload::Create {
                slot,
                width,
                height,
                pixels,
                ..
            } => {
                let verdict = self.check_create(
                    *slot,
                    [*width, *height],
                    pixels.len(),
                    pixels.capacity(),
                    waiting,
                );
                if let Verdict::Refuse(_) = verdict {
                    self.failed.insert(*slot);
                }
                verdict
            }
            PictureUpload::Release { slot } => {
                if !self.used.remove(*slot) {
                    return Verdict::Refuse(WARN_PICTURE_UPLOAD_INVALID);
                }
                match last_step_of(*slot, earlier) {
                    Some((at, PictureUpload::Create { .. })) => Verdict::Cancel(at),
                    _ => Verdict::Keep { bytes: 0 },
                }
            }
        }
    }

    /// Decides a create of `len` pixel bytes, in a buffer that holds `held` bytes, into `slot`,
    /// with `waiting` bytes queued: the length must match the sides, and the whole buffer counts
    /// against the pending bound.
    fn check_create(
        &mut self,
        slot: TextureSlot,
        sides: [u32; 2],
        len: usize,
        held: usize,
        waiting: usize,
    ) -> Verdict {
        let side_ok = |side: u32| (1..=MAX_PICTURE_SIDE_PX).contains(&side);
        let expected = (sides[0] as usize)
            .checked_mul(sides[1] as usize)
            .and_then(|texels| texels.checked_mul(4));
        if !slot.exists()
            || self.used.contains(slot)
            || !sides.into_iter().all(side_ok)
            || expected != Some(len)
        {
            return Verdict::Refuse(WARN_PICTURE_UPLOAD_INVALID);
        }
        if waiting.saturating_add(held) > MAX_PENDING_PICTURE_BYTES {
            return Verdict::Refuse(WARN_PICTURE_PENDING_FULL);
        }
        self.used.insert(slot);
        Verdict::Keep { bytes: held }
    }
}

/// The bytes `upload`'s buffer holds when it is a picture create (its capacity: the whole block
/// stays allocated until the create is drawn or dropped), else 0.
fn create_bytes(upload: &TextureUpload) -> usize {
    match upload {
        TextureUpload::Picture(PictureUpload::Create { pixels, .. }) => pixels.capacity(),
        _ => 0,
    }
}

/// The last picture step of `slot` in `steps`, with its index.
fn last_step_of(slot: TextureSlot, steps: &[TextureUpload]) -> Option<(usize, &PictureUpload)> {
    steps
        .iter()
        .enumerate()
        .rev()
        .find_map(|(at, upload)| match upload {
            TextureUpload::Picture(step @ PictureUpload::Create { slot: s, .. })
            | TextureUpload::Picture(step @ PictureUpload::Release { slot: s }) => {
                (*s == slot).then_some((at, step))
            }
            _ => None,
        })
}

#[cfg(test)]
mod tests;
