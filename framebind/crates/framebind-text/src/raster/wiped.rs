//! A byte buffer that is wiped when it is dropped: the decoded and scaled pixels of a strike
//! bitmap live in one until the bitmap is made, and the coverage of a colour glyph's clip for as
//! long as the clip does, so no copy of them is left to the allocator on any path out, an early
//! return or an unwind included.

use std::ops::{Deref, DerefMut};

use crate::atlas::wipe;

/// Bytes that are zeroed ([`wipe`]) when dropped. It never grows past the length it
/// was made for, so no block holding its bytes is freed by a reallocation; only the bytes
/// written are wiped, as the room past them was never written.
pub(crate) struct WipedBytes {
    bytes: Vec<u8>,
    /// The most bytes it holds: the room asked for (a `Vec` may have more).
    limit: usize,
}

impl WipedBytes {
    /// An empty buffer for `len` bytes and no more.
    pub(crate) fn with_capacity(len: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(len),
            limit: len,
        }
    }

    /// `len` zero bytes.
    pub(crate) fn zeroed(len: usize) -> Self {
        Self {
            bytes: vec![0; len],
            limit: len,
        }
    }

    /// `len` zero bytes, in the block of `zeros` when it has room for them. `zeros` holds nothing
    /// but zeros ([`WipedBytes::into_zeros`]).
    pub(crate) fn zeroed_in(mut zeros: Vec<u8>, len: usize) -> Self {
        debug_assert!(zeros.iter().all(|b| *b == 0), "the block was not wiped");
        if zeros.capacity() < len {
            return Self::zeroed(len);
        }
        zeros.resize(len, 0);
        Self {
            bytes: zeros,
            limit: len,
        }
    }

    /// A copy of `bytes`, in the block of `zeros` when it has room for them.
    pub(crate) fn copy_in(zeros: Vec<u8>, bytes: &[u8]) -> Self {
        let mut copy = Self::zeroed_in(zeros, bytes.len());
        copy.copy_from_slice(bytes);
        copy
    }

    /// A copy of `bytes`.
    #[cfg(test)]
    pub(crate) fn copy_of(bytes: &[u8]) -> Self {
        Self::copy_in(Vec::new(), bytes)
    }

    /// Wipes the bytes and gives their block, all zeros, for the next buffer.
    pub(crate) fn into_zeros(mut self) -> Vec<u8> {
        wipe(&mut self.bytes);
        std::mem::take(&mut self.bytes)
    }

    /// Appends `bytes`; `false`, and nothing written, when they do not fit.
    pub(crate) fn extend(&mut self, bytes: &[u8]) -> bool {
        if self.limit - self.bytes.len() < bytes.len() {
            return false;
        }
        self.bytes.extend_from_slice(bytes);
        true
    }

    /// Keeps the first `len` bytes: those past them are wiped first, then dropped (the room
    /// stays, as `Vec::truncate` keeps it).
    pub(crate) fn truncate(&mut self, len: usize) {
        if let Some(tail) = self.bytes.get_mut(len..) {
            wipe(tail);
        }
        self.bytes.truncate(len);
    }

    /// The bytes, handed on unwiped: the caller keeps them (a bitmap, which the atlas wipes
    /// when it evicts it).
    pub(crate) fn into_vec(mut self) -> Vec<u8> {
        std::mem::take(&mut self.bytes)
    }
}

impl Deref for WipedBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl DerefMut for WipedBytes {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl Drop for WipedBytes {
    fn drop(&mut self) {
        let bytes = &mut self.bytes;
        super::png::stage(super::png::Stage::Wipe, || wipe(bytes));
    }
}
