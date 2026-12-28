//! Reads the compositor's keymap from the descriptor of `wl_keyboard.keymap`.
//!
//! The file is read and not mapped, as the protocol suggests. If the compositor cut a mapped file
//! short, the process would end with `SIGBUS`.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;

/// A keymap of four layouts is under 100 KiB.
pub(crate) const MAX_KEYMAP_BYTES: u32 = 1 << 20;

/// The first `size` bytes of `file`. `None` if `size` is 0, past [`MAX_KEYMAP_BYTES`] or past the
/// end of the file, or if the read fails. Does not move the file's offset, which other clients may
/// share.
pub(crate) fn read_keymap(file: OwnedFd, size: u32) -> Option<Vec<u8>> {
    let file = File::from(file);
    let real = file.metadata().ok()?.len();
    if size == 0 || size > MAX_KEYMAP_BYTES || u64::from(size) > real {
        return None;
    }
    let mut text = vec![0; usize::try_from(size).ok()?];
    file.read_exact_at(&mut text, 0).ok()?;
    Some(text)
}

#[cfg(test)]
mod tests;
