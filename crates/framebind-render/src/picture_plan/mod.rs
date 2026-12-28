//! Checks the picture steps of an upload stream before a backend sees them. What stays in the queue
//! is valid, and what is refused is dropped, which wipes its pixels.
//!
//! Steps are checked when they are queued, not when they are drawn, so the limit on waiting bytes
//! also covers skipped frames.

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

/// A step names no valid slot, does not fit the slot's state, or has wrong sizes.
pub(crate) const WARN_PICTURE_UPLOAD_INVALID: &str = "PictureUploadInvalid";
/// A create would exceed [`MAX_PENDING_PICTURE_BYTES`].
pub(crate) const WARN_PICTURE_PENDING_FULL: &str = "PicturePendingFull";
/// The device could not make the texture of a create. The slot is marked failed.
pub(crate) const WARN_PICTURE_CREATE_FAILED: &str = "PictureCreateFailed";

/// The state of the slots once every queued step is applied.
#[derive(Debug, Default)]
pub(crate) struct PicturePlan {
    /// The slots that hold a picture.
    used: SlotSet,
    /// The slots whose create was refused since the last [`PicturePlan::take_failed`].
    failed: SlotSet,
}

/// What happens to a picture step.
enum Verdict {
    /// Stays. `bytes` is the size of a create's buffer.
    Keep { bytes: usize },
    /// Is dropped, with this warning.
    Refuse(&'static str),
    /// Is dropped together with the create at this index, which it undoes.
    Cancel(usize),
}

impl PicturePlan {
    /// Appends `new` to `pending` and checks its picture steps. Calls `warn` for each refused one.
    /// Atlas steps pass unchecked.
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

    /// Takes the slots whose create was refused since the last call.
    pub(crate) fn take_failed(&mut self) -> SlotSet {
        mem::take(&mut self.failed)
    }

    /// Counts `slot` as empty, because its texture is missing. The app reuses a failed slot without
    /// releasing it first.
    pub(crate) fn forget(&mut self, slot: TextureSlot) {
        self.used.remove(slot);
    }

    /// `earlier` are the steps queued before `step`, and `waiting` the bytes of their creates.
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

    /// `len` is the length of the pixels and `held` the size of their buffer.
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

/// The size of a create's buffer, 0 for any other step.
fn create_bytes(upload: &TextureUpload) -> usize {
    match upload {
        TextureUpload::Picture(PictureUpload::Create { pixels, .. }) => pixels.capacity(),
        _ => 0,
    }
}

/// The last step for `slot` in `steps`, with its index.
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
