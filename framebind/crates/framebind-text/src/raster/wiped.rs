//! A byte buffer for glyph pixels, which tell what text was shown. Wiped on drop, so no early
//! return or unwind leaves them to the allocator.

use std::ops::{Deref, DerefMut};

use crate::atlas::wipe;

/// Bytes that are zeroed when dropped. The buffer never grows past the length it was made for, so
/// no reallocation frees a block with pixels in it.
pub(crate) struct WipedBytes {
    bytes: Vec<u8>,
    /// The length asked for. A `Vec` may have more room.
    limit: usize,
}

impl WipedBytes {
    pub(crate) fn with_capacity(len: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(len),
            limit: len,
        }
    }

    pub(crate) fn zeroed(len: usize) -> Self {
        Self {
            bytes: vec![0; len],
            limit: len,
        }
    }

    /// `len` zero bytes, in the block of `zeros` when it has room. `zeros` must hold nothing but
    /// zeros.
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

    /// A copy of `bytes`, in the block of `zeros` when it has room.
    pub(crate) fn copy_in(zeros: Vec<u8>, bytes: &[u8]) -> Self {
        let mut copy = Self::zeroed_in(zeros, bytes.len());
        copy.copy_from_slice(bytes);
        copy
    }

    #[cfg(test)]
    pub(crate) fn copy_of(bytes: &[u8]) -> Self {
        Self::copy_in(Vec::new(), bytes)
    }

    /// Wipes the bytes and returns their block for the next buffer.
    pub(crate) fn into_zeros(mut self) -> Vec<u8> {
        wipe(&mut self.bytes);
        std::mem::take(&mut self.bytes)
    }

    /// Appends `bytes`. Returns false and writes nothing when they do not fit.
    pub(crate) fn extend(&mut self, bytes: &[u8]) -> bool {
        if self.limit - self.bytes.len() < bytes.len() {
            return false;
        }
        self.bytes.extend_from_slice(bytes);
        true
    }

    /// Keeps the first `len` bytes and wipes the rest.
    pub(crate) fn truncate(&mut self, len: usize) {
        if let Some(tail) = self.bytes.get_mut(len..) {
            wipe(tail);
        }
        self.bytes.truncate(len);
    }

    /// Hands the bytes on unwiped. The caller has to wipe them, as the atlas does when it evicts a
    /// bitmap.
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
