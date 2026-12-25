//! A reply's bytes, as the app gets them.

use std::fmt;
use std::ops::Deref;

use zeroize::Zeroizing;

use super::bridge::wipe;

/// The bytes of a plugin reply. On a sensitive channel they are wiped when the `Payload` drops,
/// wherever that happens: after the callback, in a panicking callback, in a signal that is
/// disposed or refuses the value, with the runtime, and for every clone. `Debug` never shows
/// the bytes, and shows the length only of a payload that is not sensitive.
///
/// Read it as a `&[u8]` (`Deref`), or take the bytes out with [`Payload::into_vec`].
pub struct Payload {
    bytes: Vec<u8>,
    sensitive: bool,
}

impl Payload {
    pub(crate) fn new(bytes: Vec<u8>, sensitive: bool) -> Payload {
        Payload { bytes, sensitive }
    }

    /// The bytes, out of the `Payload`, in the same buffer. They are wiped when the returned
    /// value drops, on every channel; a copy made from them is the caller's to wipe.
    ///
    /// ```compile_fail,E0308
    /// # use framebind_core::plugin::Payload;
    /// fn keep(reply: Payload) -> Vec<u8> {
    ///     reply.into_vec() // a `Vec<u8>` would be freed with the bytes still in it
    /// }
    /// ```
    pub fn into_vec(mut self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(std::mem::take(&mut self.bytes))
    }

    /// Whether it came on a sensitive channel (and is wiped when it drops).
    pub fn is_sensitive(&self) -> bool {
        self.sensitive
    }
}

impl Deref for Payload {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl Clone for Payload {
    /// A copy with the same flag, wiped on its own drop when sensitive.
    fn clone(&self) -> Payload {
        Payload::new(self.bytes.clone(), self.sensitive)
    }
}

/// Compares the bytes only, and not in constant time: it is for tests and plain data. To
/// check a secret against another, use a constant-time comparison instead.
impl PartialEq for Payload {
    fn eq(&self, other: &Payload) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for Payload {}

impl fmt::Debug for Payload {
    /// Never the bytes; the length only of a payload that is not sensitive.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("Payload");
        if self.sensitive {
            return s.field("sensitive", &true).finish_non_exhaustive();
        }
        s.field("len", &self.bytes.len())
            .field("sensitive", &false)
            .finish()
    }
}

impl Drop for Payload {
    fn drop(&mut self) {
        if self.sensitive {
            wipe(&mut self.bytes);
        }
    }
}
