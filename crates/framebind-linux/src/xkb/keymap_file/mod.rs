//! The compositor's keymap, from the file descriptor and the size of `wl_keyboard.keymap`, read
//! into a buffer of its own.
//!
//! The text is read, not mapped as the protocol suggests: a compositor that cuts the file short
//! while it is read makes the read fail, where a mapped page past the new end would end the
//! process with `SIGBUS`. The bytes are the same either way, and a keymap is read once per
//! layout change.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;

/// The largest keymap read. One of four layouts is under 100 KiB.
pub(crate) const MAX_KEYMAP_BYTES: u32 = 1 << 20;

/// The first `size` bytes of `file`, or `None` when `size` is 0 or past [`MAX_KEYMAP_BYTES`], the
/// file is shorter, or the read fails, a file cut short while it is read among them. The
/// descriptor is closed either way, and the file's offset is not moved: the compositor may share
/// the descriptor's file with other clients.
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
