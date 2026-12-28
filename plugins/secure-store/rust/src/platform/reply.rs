use framebind_core::plugin::Writer;
use zeroize::Zeroizing;

use crate::secret::Secret;
use crate::security::StoreSecurity;
use crate::wire::{FOUND, NONE, start_message};

/// A finished reply, wiped when it drops.
pub(crate) struct Reply(Zeroizing<Vec<u8>>);

impl Reply {
    fn of(message: Writer) -> Reply {
        Reply(Zeroizing::new(message.finish()))
    }

    /// The bytes for the call's reply, which wipes them once they are sent. Nothing else does from
    /// here on, so call it in the hand-over itself.
    pub(crate) fn into_vec(mut self) -> Vec<u8> {
        std::mem::take(&mut *self.0)
    }

    #[cfg(any(fuzzing, test))]
    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// Of a put, a `clear` and an `unlock`.
pub(crate) fn empty() -> Reply {
    Reply::of(start_message())
}

pub(crate) fn none() -> Reply {
    let mut message = start_message();
    message.u8(NONE);
    Reply::of(message)
}

/// The engine has checked the secret's size.
pub(crate) fn found(secret: &Secret) -> Reply {
    let mut message = start_message();
    message.u8(FOUND).bytes(secret.expose());
    Reply::of(message)
}

pub(crate) fn deleted(was_there: bool) -> Reply {
    let mut message = start_message();
    message.bool(was_there);
    Reply::of(message)
}

pub(crate) fn security(security: StoreSecurity) -> Reply {
    let mut message = start_message();
    message
        .u8(security.readers.number())
        .u8(security.key.number());
    Reply::of(message)
}
