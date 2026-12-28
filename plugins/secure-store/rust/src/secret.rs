use std::fmt;

use zeroize::{Zeroize, Zeroizing};

/// A secret's bytes, wiped when it drops.
///
/// It is not `Clone`, has no `==` (which would not run in constant time), and its `Debug` prints
/// only the length. A copy made from [`expose`](Secret::expose) is the caller's to wipe.
///
/// ```
/// use framebind_plugin_secure_store::Secret;
///
/// let secret = Secret::new(b"a token".to_vec().into());
/// assert_eq!(secret.expose(), b"a token");
/// assert_eq!(format!("{secret:?}"), "Secret { len: 7 }");
/// ```
pub struct Secret(Zeroizing<Vec<u8>>);

impl Secret {
    /// Takes over `bytes` without copying them.
    pub fn new(bytes: Zeroizing<Vec<u8>>) -> Secret {
        Secret(bytes)
    }

    /// The last `len` bytes of `message`, moved to the front of its own buffer, so no second copy
    /// is made. Every byte behind them is wiped. `len` is at most the message's length.
    pub(crate) fn from_end_of(mut message: Zeroizing<Vec<u8>>, len: usize) -> Secret {
        let start = message.len() - len;
        message.copy_within(start.., 0);
        message[len..].zeroize();
        message.truncate(len);
        Secret(message)
    }

    /// The bytes.
    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    /// The bytes in the same buffer, still wiped when they drop.
    pub fn into_bytes(self) -> Zeroizing<Vec<u8>> {
        self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secret")
            .field("len", &self.0.len())
            .finish()
    }
}
