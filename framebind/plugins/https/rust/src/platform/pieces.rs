//! The part of a response's body that no named length made room for, kept in pieces of one size
//! until its length is known.

use crate::limits::MAX_BODY_BYTES;

/// The room of one piece, 64 KiB; the last one a cap allows is smaller.
///
/// It is under glibc's first mmap threshold (128 KiB) on purpose. glibc raises that threshold, for
/// the whole process and for good, when a block over it is freed, and later blocks of that size
/// then come from its heaps, whose free space it gives back later or never. Pieces of this size
/// do not move it.
const PIECE_BYTES: usize = 64 * 1024;

/// The most pieces of one body, 512: a body of `MAX_BODY_BYTES` in pieces of `PIECE_BYTES`.
const MAX_PIECES: usize = 512;
const _: () = assert!(MAX_PIECES == MAX_BODY_BYTES.div_ceil(PIECE_BYTES));

/// One piece: its bytes, and the room it was made with. It is wiped when it drops.
struct Piece(Vec<u8>);

impl Drop for Piece {
    /// Writes zeros over the whole room, then `zeroize`'s barrier, so the compiler keeps them.
    /// `Zeroize` for a `Vec` writes byte by byte, measured 4 ms slower on a body of 32 MiB.
    fn drop(&mut self) {
        let room = self.0.capacity();
        self.0.clear();
        // Within the capacity, so the piece stays where it is.
        self.0.resize(room, 0);
        zeroize::optimization_barrier(self.0.as_slice());
    }
}

/// Bytes collected in pieces, up to a cap. A piece is made when the one before it is full and
/// never grows, so no byte is copied until [`move_into`](Self::move_into). Every piece is wiped
/// before it is freed.
pub(super) struct Pieces {
    /// With room for every piece from the first one on.
    list: Vec<Piece>,
    /// The bytes of every piece together.
    len: usize,
    /// The most bytes, at most `MAX_BODY_BYTES`.
    cap: usize,
}

impl Pieces {
    /// No piece, and no room reserved, for at most `cap` bytes.
    pub(super) fn new(cap: usize) -> Pieces {
        Pieces {
            list: Vec::new(),
            len: 0,
            cap,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// Appends `bytes`, which the caller checked against the cap.
    pub(super) fn push(&mut self, mut bytes: &[u8]) {
        debug_assert!(bytes.len() <= self.cap - self.len, "checked by the caller");
        while !bytes.is_empty() {
            let piece = self.piece_with_room();
            let (now, later) = bytes.split_at(bytes.len().min(piece.capacity() - piece.len()));
            // Within the capacity, so the piece stays where it is.
            piece.extend_from_slice(now);
            self.len += now.len();
            bytes = later;
        }
    }

    /// The last piece, or a new one when it is full or there is none.
    fn piece_with_room(&mut self) -> &mut Vec<u8> {
        if self.list.is_empty() {
            // Once, before the first piece: a list that grew would leave a block between the
            // pieces, and the allocator could not give back the pieces below it.
            let count = self.cap.div_ceil(PIECE_BYTES).min(MAX_PIECES);
            self.list = Vec::with_capacity(count);
        }
        let last = self.list.last();
        if last.is_none_or(|Piece(bytes)| bytes.len() == bytes.capacity()) {
            let room = (self.cap - self.len).min(PIECE_BYTES);
            self.list.push(Piece(Vec::with_capacity(room)));
        }
        &mut self
            .list
            .last_mut()
            .expect("just pushed when there was none")
            .0
    }

    /// Copies the bytes into `target`, which has their length, and wipes and frees each piece as
    /// soon as it is copied, so that at most one piece's bytes are there twice.
    ///
    /// The newest piece goes first. An allocator that keeps blocks in a row gives memory back from
    /// the row's end, so freed from the front the pieces would all stay until the last one.
    pub(super) fn move_into(mut self, target: &mut [u8]) {
        let mut end = self.len;
        while let Some(piece) = self.list.pop() {
            let start = end - piece.0.len();
            target[start..end].copy_from_slice(&piece.0);
            end = start;
        }
    }
}
