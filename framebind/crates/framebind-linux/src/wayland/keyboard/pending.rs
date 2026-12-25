//! The text of a dead key, or of a Compose key's sequence, that waits for its next key.

use framebind_core::image::Zeroizing;

/// The longest sequence whose text is kept, in keys: the longest libxkbcommon takes
/// (`MAX_LHS_LEN` in its `compose/parser.h`).
pub(crate) const MAX_WAITING_KEYS: usize = 10;

/// The room of the text: each key gives at most one character, of at most four bytes.
pub(super) const MAX_WAITING_BYTES: usize = 4 * MAX_WAITING_KEYS;

/// What waits, in place and never on the heap.
///
/// No `Debug`: it may be part of a password. The bytes are wiped when the wait ends and on drop.
pub(super) struct Waiting {
    open: bool,
    bytes: Zeroizing<[u8; MAX_WAITING_BYTES]>,
    len: usize,
}

impl Default for Waiting {
    fn default() -> Waiting {
        Waiting {
            open: false,
            bytes: Zeroizing::new([0; MAX_WAITING_BYTES]),
            len: 0,
        }
    }
}

impl Waiting {
    /// Whether a sequence waits, also one with no text.
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Adds the key that shows `character`, or nothing. False, with nothing added, at
    /// [`MAX_WAITING_KEYS`] characters.
    pub(super) fn push(&mut self, character: Option<char>) -> bool {
        self.open = true;
        let Some(character) = character else {
            return true;
        };
        let end = self.len + character.len_utf8();
        let Some(room) = self.bytes.get_mut(self.len..end) else {
            return false;
        };
        character.encode_utf8(room);
        self.len = end;
        true
    }

    /// The text so far.
    pub(super) fn text(&self) -> &str {
        // Only whole characters were written.
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }

    /// Ends the wait and wipes the text: the old value wipes itself as it drops.
    pub(super) fn clear(&mut self) {
        *self = Waiting::default();
    }

    #[cfg(test)]
    pub(super) fn bytes(&self) -> &[u8] {
        &*self.bytes
    }
}
