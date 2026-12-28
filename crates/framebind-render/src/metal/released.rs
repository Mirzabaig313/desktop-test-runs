//! The textures a renderer has let go of and not freed. Each is zeroed first, a replaced atlas by the
//! CPU and any other on the GPU, and freed only once the frame's command buffer has completed without
//! an error.
//!
//! A frame zeroes what is pending ([`Released::encode_clears`]). Once committed, the textures wait
//! for its frame slot ([`Released::committed`]) and are freed when that slot is ready again
//! ([`Released::settle`]). After a failed clear they stay here for the next one.

use objc2::runtime::ProtocolObject;
use objc2_metal::MTLCommandBuffer;

use super::atlas::encode_clear;
use super::owed::Texture;
use crate::backend::{MAX_PICTURE_TEXTURES, RenderError};
use crate::frame::FRAMES_IN_FLIGHT;

/// The room each list starts with. The picture plan keeps at most one release of a slot in a frame,
/// so pictures alone never make a list grow.
pub(super) const MAX_RELEASED_PICTURES: usize = MAX_PICTURE_TEXTURES as usize;

pub(super) struct Released {
    /// Not known to be zeroed.
    pending: Vec<Texture>,
    /// Zeroed by the last command buffer of the frame slot, which is not known to have completed, or
    /// by the CPU before it.
    slots: [Vec<Texture>; FRAMES_IN_FLIGHT as usize],
}

impl Released {
    /// `pending` is what an earlier renderer left uncleared.
    pub(super) fn new(mut pending: Vec<Texture>) -> Released {
        pending.reserve(MAX_RELEASED_PICTURES);
        Released {
            pending,
            slots: std::array::from_fn(|_| Vec::with_capacity(MAX_RELEASED_PICTURES)),
        }
    }

    /// Lets go of `texture`. No draw encoded from now on may read it.
    pub(super) fn push(&mut self, texture: Texture) {
        self.pending.push(texture);
    }

    pub(super) fn append(&mut self, textures: &mut Vec<Texture>) {
        self.pending.append(textures);
    }

    /// Adds a texture that is zeroed already, which frees it once `slot`'s last command buffer has
    /// completed.
    pub(super) fn push_cleared(&mut self, slot: usize, texture: Texture) {
        self.slots[slot].push(texture);
    }

    /// The textures are tracked and on one queue, so Metal runs the clears after every earlier
    /// read.
    pub(super) fn encode_clears(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        self.pending
            .iter()
            .try_for_each(|texture| encode_clear(command_buffer, texture))
    }

    /// The command buffer that zeroes what was pending is committed as `slot`'s.
    pub(super) fn committed(&mut self, slot: usize) {
        self.slots[slot].append(&mut self.pending);
    }

    pub(super) fn waits_for(&self, slot: usize) -> bool {
        !self.slots[slot].is_empty()
    }

    /// Frees what `slot`'s last command buffer zeroed. Call it only once that buffer's status is
    /// `Completed`: a texture freed before may keep its pixels.
    pub(super) fn settle(&mut self, slot: usize) {
        self.slots[slot].clear();
    }

    pub(super) fn pending(&self) -> &[Texture] {
        &self.pending
    }

    /// Frees what was pending. Call it only once a command buffer that zeroed all of it has the
    /// status `Completed`.
    pub(super) fn free_pending(&mut self) {
        self.pending.clear();
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &Texture> {
        self.pending.iter().chain(self.slots.iter().flatten())
    }
}
