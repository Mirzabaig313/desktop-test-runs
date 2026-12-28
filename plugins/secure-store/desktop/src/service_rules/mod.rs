//! What the answers of a keyring mean.

use std::cmp::Ordering;

use framebind_plugin_secure_store::{MAX_SECRET_BYTES, Secret};

/// Four for each name an app can have. A search that gives more is damaged: this crate's apps did
/// not store that many.
pub(crate) const MAX_SEARCH_MATCHES: usize = 1_024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Every collection that is shown is open, and none has an item.
    Nothing,
    /// No item was given, and a locked collection may have one that the service does not mention.
    /// **Never "nothing":** an app reads that as a lost secret.
    MaybeLocked,
    /// An item is locked. An open one beside it can be the older one.
    Locked,
    /// Every item that was given is open.
    Open,
}

/// `may_hide_one` says that something is there which may hold an item and does not show it: a
/// locked collection, or one that is not shown at all.
pub(crate) fn standing(open: usize, locked: usize, may_hide_one: bool) -> Standing {
    match (open, locked) {
        (_, 1..) => Standing::Locked,
        (1.., 0) => Standing::Open,
        (0, 0) if may_hide_one => Standing::MaybeLocked,
        (0, 0) => Standing::Nothing,
    }
}

pub(crate) fn is_within_the_cap(open: usize, locked: usize) -> bool {
    open.saturating_add(locked) <= MAX_SEARCH_MATCHES
}

/// Of two items changed in the same second the older is the one whose path sorts first, so any two
/// programs agree on which one stays.
pub(crate) fn by_age(a: (u64, &str), b: (u64, &str)) -> Ordering {
    a.cmp(&b)
}

/// Never a type of text: KWallet turns the bytes of one into a string, which damages a key.
pub(crate) const CONTENT_TYPE: &str = "application/octet-stream";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoSecret {
    /// It has no bytes and another type than a secret of ours: the service made the item and never
    /// got the secret. KeePassXC leaves one when it ends a new item's window half way.
    NeverWritten,
    /// It has no bytes. KWallet also answers so for an item whose wallet closed meanwhile.
    Empty,
    /// It is larger than a secret can be, or was not sent with the plain transfer.
    Damaged,
}

/// The plain transfer leaves `parameters` empty. The secret is copied once, into the buffer that
/// wipes itself.
pub(crate) fn read_secret(
    parameters: &[u8],
    value: &[u8],
    content_type: &str,
) -> Result<Secret, NoSecret> {
    if !parameters.is_empty() || value.len() > MAX_SECRET_BYTES {
        return Err(NoSecret::Damaged);
    }
    if value.is_empty() {
        return Err(if content_type == CONTENT_TYPE {
            NoSecret::Empty
        } else {
            NoSecret::NeverWritten
        });
    }
    Ok(Secret::new(value.to_vec().into()))
}

#[cfg(test)]
mod tests;
