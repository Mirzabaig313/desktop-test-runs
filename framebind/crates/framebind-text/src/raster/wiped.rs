//! A byte buffer that is wiped when it is dropped: the decoded and scaled pixels of a strike
//! bitmap live in one until the bitmap is made, so no copy of them is left to the allocator on
//! any path out, an early return or an unwind included.

use std::ops::{Deref, DerefMut};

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

/// Zeroes `bytes` with one fill, then passes them through `zeroize::optimization_barrier`, an
/// `asm!` statement the compiler must assume reads them, so the zeros are not removed as dead
/// stores before the block is freed (the way `wrap::wipe_vec` and `Scene::wipe` wipe). The
/// volatile write per byte of `crate::atlas::wipe` costs about a quarter of a nanosecond a byte
/// here, and a strike scaled from 136 px wipes about 110 KB. Counted as `crate::atlas::wipe`
/// counts its bytes, for the tests that each copy is wiped.
fn wipe(bytes: &mut [u8]) {
    #[cfg(test)]
    crate::atlas::count_wiped(bytes.len());
    bytes.fill(0);
    zeroize::optimization_barrier(&*bytes);
}
