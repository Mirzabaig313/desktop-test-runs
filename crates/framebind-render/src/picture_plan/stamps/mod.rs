//! Gives each picture that enters a slot a number no other picture of the backend has. The glass
//! plan uses it to notice that the content of a slot changed.

use std::num::NonZeroU64;

use crate::backend::{MAX_PICTURE_TEXTURES, PictureUpload, TextureSlot, TextureUpload};

/// The number of the picture in each slot, 0 when it is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PictureStamps([u64; MAX_PICTURE_TEXTURES as usize]);

impl PictureStamps {
    /// Every slot is empty.
    pub(crate) const NONE: PictureStamps = PictureStamps([0; MAX_PICTURE_TEXTURES as usize]);

    /// Every slot holds a picture that never changes. For a plan made without a backend.
    #[cfg_attr(
        not(any(test, feature = "glass")),
        expect(dead_code, reason = "only the glass plan asks")
    )]
    pub(crate) const ALL: PictureStamps = PictureStamps([1; MAX_PICTURE_TEXTURES as usize]);

    /// The number of the picture in `slot`, or `None` when it is empty.
    #[cfg_attr(
        not(any(test, feature = "glass")),
        expect(dead_code, reason = "only the glass plan asks")
    )]
    pub(crate) fn of(&self, slot: TextureSlot) -> Option<NonZeroU64> {
        self.0
            .get(slot.index() as usize)
            .copied()
            .and_then(NonZeroU64::new)
    }

    fn set(&mut self, slot: TextureSlot, number: u64) {
        if let Some(held) = self.0.get_mut(slot.index() as usize) {
            *held = number;
        }
    }
}

/// The numbers of a backend's slots.
#[derive(Debug)]
pub(crate) struct StampBook {
    stamps: PictureStamps,
    last: u64,
}

impl Default for StampBook {
    fn default() -> Self {
        StampBook {
            stamps: PictureStamps::NONE,
            last: 0,
        }
    }
}

impl StampBook {
    #[cfg_attr(
        not(any(test, feature = "glass")),
        expect(dead_code, reason = "only the glass plan asks")
    )]
    pub(crate) fn now(&self) -> &PictureStamps {
        &self.stamps
    }

    /// `slot` holds a new picture.
    pub(crate) fn filled(&mut self, slot: TextureSlot) {
        self.last += 1;
        self.stamps.set(slot, self.last);
    }

    /// `slot` is empty.
    pub(crate) fn emptied(&mut self, slot: TextureSlot) {
        self.stamps.set(slot, 0);
    }

    /// A create for `slot` failed. Uses up a number, because [`StampBook::after`] has already given
    /// it to the frame's plan.
    pub(crate) fn refused(&mut self, slot: TextureSlot) {
        self.last += 1;
        self.emptied(slot);
    }

    /// The numbers once `steps` are carried out, if every create succeeds.
    pub(crate) fn after(&self, steps: &[TextureUpload]) -> PictureStamps {
        let (mut stamps, mut last) = (self.stamps.clone(), self.last);
        for step in steps {
            match step {
                TextureUpload::Picture(PictureUpload::Create { slot, .. }) => {
                    last += 1;
                    stamps.set(*slot, last);
                }
                TextureUpload::Picture(PictureUpload::Release { slot }) => stamps.set(*slot, 0),
                _ => {}
            }
        }
        stamps
    }
}

#[cfg(test)]
mod tests;
