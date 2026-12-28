//! The text of an unfinished dead key or Compose sequence.

use framebind_core::image::Zeroizing;

/// The longest sequence libxkbcommon takes (`MAX_LHS_LEN` in its `compose/parser.h`).
pub(crate) const MAX_WAITING_KEYS: usize = 10;

/// Each key adds at most one character.
pub(super) const MAX_WAITING_BYTES: usize = 4 * MAX_WAITING_KEYS;

/// The keys typed so far, kept off the heap.
///
/// No `Debug`, because it may be part of a password. The bytes are wiped on drop.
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
    /// True also for a sequence without any text.
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Adds a key, which may show no character. False if there is no room.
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

    pub(super) fn text(&self) -> &str {
        // Only whole characters are written.
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }

    /// Ends the sequence. The old value is wiped as it drops.
    pub(super) fn clear(&mut self) {
        *self = Waiting::default();
    }

    #[cfg(test)]
    pub(super) fn bytes(&self) -> &[u8] {
        &*self.bytes
    }
}
