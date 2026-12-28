use super::{BinaryError, ByteSource, MAX_PIECE_BYTES};

/// Whether `found` is true for a piece of `source`.
///
/// It gets some bytes, and how many of them it has seen before. Each piece starts with the last
/// `overlap` bytes of the one before, so anything up to that length is whole in one of them.
pub(crate) fn any_piece<S: ByteSource + ?Sized>(
    source: &S,
    overlap: usize,
    found: &dyn Fn(&[u8], usize) -> bool,
) -> Result<bool, BinaryError> {
    let mut kept: Vec<u8> = Vec::new();
    let mut offset = 0_u64;
    while offset < source.size() {
        let left = source.size().saturating_sub(offset);
        let length =
            usize::try_from(left).map_or(MAX_PIECE_BYTES, |left| left.min(MAX_PIECE_BYTES));
        let piece = source
            .read_at(offset, length)
            .map_err(|error| BinaryError::Read(error.kind()))?;
        if piece.is_empty() {
            return Err(BinaryError::Read(std::io::ErrorKind::UnexpectedEof));
        }
        offset = offset.saturating_add(u64::try_from(piece.len()).unwrap_or(u64::MAX));
        let seen = kept.len();
        kept.extend_from_slice(&piece);
        if found(&kept, seen) {
            return Ok(true);
        }
        kept.drain(..kept.len().saturating_sub(overlap));
    }
    Ok(false)
}
