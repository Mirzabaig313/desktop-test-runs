//! Which picture each slot holds, as a number no other picture of the backend has.
//!
//! The glass plan keys a kept backdrop by it: a slot that is freed and filled again, a create the device
//! refused and one that comes late each change the number, whatever the scene's own
//! [`Picture::generation`](crate::scene::Picture::generation) says.

use std::num::NonZeroU64;

use crate::backend::{MAX_PICTURE_TEXTURES, PictureUpload, TextureSlot, TextureUpload};

/// The number of the picture in each slot, 0 for a slot that holds none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PictureStamps([u64; MAX_PICTURE_TEXTURES as usize]);

impl PictureStamps {
    /// Every slot holds none.
    pub(crate) const NONE: PictureStamps = PictureStamps([0; MAX_PICTURE_TEXTURES as usize]);

    /// Every slot holds a picture that never changes: for a plan made with no slots to ask, where the
    /// scene's generations alone tell one picture from another.
    #[cfg_attr(
        not(any(test, feature = "glass")),
        expect(dead_code, reason = "only the glass plan asks")
    )]
    pub(crate) const ALL: PictureStamps = PictureStamps([1; MAX_PICTURE_TEXTURES as usize]);

    /// The number of the picture in `slot`; `None` when it holds none.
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

/// The numbers of one backend's slots, and the last one given.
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
    /// The numbers now.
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

    /// `slot` holds none.
    pub(crate) fn emptied(&mut self, slot: TextureSlot) {
        self.stamps.set(slot, 0);
    }

    /// A create into `slot` gave no texture. It takes a number all the same: the one
    /// [`StampBook::after`] told the frame's plan it would have, which no later picture may have.
    pub(crate) fn refused(&mut self, slot: TextureSlot) {
        self.last += 1;
        self.emptied(slot);
    }

    /// The numbers once a backend has carried out `steps`, the steps the picture plan kept, and the device
    /// gave every texture they ask for.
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
