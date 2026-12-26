//! The textures a renderer has let go of and not freed: each is zeroed by a command buffer of the
//! renderer and freed only once that buffer is seen ended without an error.
//!
//! A frame's command buffer zeroes what waits for a clear ([`Released::encode_clears`]); once it is
//! committed the textures wait for its frame slot ([`Released::committed`]) and are freed when the
//! slot's buffer has completed ([`Released::settle`]). A clear that fails leaves its textures here,
//! for the next one: a later frame's, the purge's, or the drop's. What the drop cannot clear goes to
//! `owed.rs`.

use objc2::runtime::ProtocolObject;
use objc2_metal::MTLCommandBuffer;

use super::atlas::encode_clear;
use super::owed::Texture;
use crate::backend::{MAX_PICTURE_TEXTURES, RenderError};
use crate::frame::FRAMES_IN_FLIGHT;

/// The released picture textures each list has room for from the start. The picture plan keeps at most
/// one release of a slot in a frame's steps, and a frame slot's list is emptied before the slot is
/// used again, so pictures alone never make a list grow. The few textures of the atlases and the glass
/// pass, and those taken over from an earlier renderer (`owed::MAX_OWED_TEXTURES`), can.
pub(super) const MAX_RELEASED_PICTURES: usize = MAX_PICTURE_TEXTURES as usize;

/// The textures let go of and not freed.
pub(super) struct Released {
    /// No command buffer is known to have zeroed them.
    pending: Vec<Texture>,
    /// Zeroed by the last command buffer of the frame slot, which has not been seen to end well.
    slots: [Vec<Texture>; FRAMES_IN_FLIGHT as usize],
}

impl Released {
    /// Nothing but `pending`, which an earlier renderer left uncleared.
    pub(super) fn new(mut pending: Vec<Texture>) -> Released {
        pending.reserve(MAX_RELEASED_PICTURES);
        Released {
            pending,
            slots: std::array::from_fn(|_| Vec::with_capacity(MAX_RELEASED_PICTURES)),
        }
    }

    /// Lets go of `texture`, which no draw encoded from now on reads.
    pub(super) fn push(&mut self, texture: Texture) {
        self.pending.push(texture);
    }

    /// Lets go of every texture of `textures`, as [`Released::push`] does.
    pub(super) fn append(&mut self, textures: &mut Vec<Texture>) {
        self.pending.append(textures);
    }

    /// Adds `texture`, which the command buffer of frame slot `slot`, just committed, zeroes.
    pub(super) fn push_cleared(&mut self, slot: usize, texture: Texture) {
        self.slots[slot].push(texture);
    }

    /// Encodes the zeroing of every texture that waits for a clear. Metal puts it after every earlier
    /// read of them: they are tracked textures of one queue.
    pub(super) fn encode_clears(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        self.pending
            .iter()
            .try_for_each(|texture| encode_clear(command_buffer, texture))
    }

    /// The command buffer that zeroes what waited is committed as frame slot `slot`'s.
    pub(super) fn committed(&mut self, slot: usize) {
        self.slots[slot].append(&mut self.pending);
    }

    /// Whether textures wait for the command buffer of frame slot `slot`.
    pub(super) fn waits_for(&self, slot: usize) -> bool {
        !self.slots[slot].is_empty()
    }

    /// Frees what frame slot `slot`'s last command buffer zeroed. Call it only once that buffer's
    /// status is `Completed`: a texture freed before may keep what it showed.
    pub(super) fn settle(&mut self, slot: usize) {
        self.slots[slot].clear();
    }

    /// The textures that wait for a clear.
    pub(super) fn pending(&self) -> &[Texture] {
        &self.pending
    }

    /// Frees what waited for a clear. Call it only once a command buffer that zeroed every texture of
    /// [`Released::pending`] has the status `Completed`.
    pub(super) fn free_pending(&mut self) {
        self.pending.clear();
    }

    /// Every texture here.
    pub(super) fn all(&self) -> impl Iterator<Item = &Texture> {
        self.pending.iter().chain(self.slots.iter().flatten())
    }
}
