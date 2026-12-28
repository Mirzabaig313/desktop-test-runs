//! The bytes of a reply.

use std::fmt;
use std::ops::Deref;

use zeroize::Zeroizing;

use super::bridge::wipe;

/// The bytes of a plugin reply, readable as a `&[u8]`. On a sensitive channel they are wiped when
/// the `Payload` or a clone of it drops. `Debug` never prints the bytes, and prints the length only
/// when they are not sensitive.
pub struct Payload {
    bytes: Vec<u8>,
    sensitive: bool,
}

impl Payload {
    pub(crate) fn new(bytes: Vec<u8>, sensitive: bool) -> Payload {
        Payload { bytes, sensitive }
    }

    /// Takes the bytes out without a copy. They are wiped when the returned value drops, on every
    /// channel. Wipe any copy you make of a secret.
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

    /// Whether it came on a sensitive channel.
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
    fn clone(&self) -> Payload {
        Payload::new(self.bytes.clone(), self.sensitive)
    }
}

/// Not in constant time. Do not check secrets with it.
impl PartialEq for Payload {
    fn eq(&self, other: &Payload) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for Payload {}

impl fmt::Debug for Payload {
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
