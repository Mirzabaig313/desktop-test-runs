//! What the answers of a keyring mean, as plain functions: whether a name is there, may be there or
//! is not, which of several items is the newest, and whether a secret is one.

use std::cmp::Ordering;

use framebind_plugin_secure_store::{MAX_SECRET_BYTES, Secret};

/// The most items that a search may give, four for each name an app can have. A search past it is
/// damaged: no app of this crate's stored them.
pub(crate) const MAX_SEARCH_MATCHES: usize = 1_024;

/// How a name, or the whole app, stands in the keyring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Every collection that is shown is open, and none has an item.
    Nothing,
    /// No item was given, and a locked collection may have one: a service may not say what a locked
    /// one holds. **It is never "nothing":** an app reads that as a lost secret.
    MaybeLocked,
    /// An item is locked. One that is open beside it can be the older one.
    Locked,
    /// Every item that was given is open.
    Open,
}

/// The table of a search: `open` and `locked` items were given, and `may_hide_one` says that
/// something is there which may hold an item and does not show it: a locked collection, or one that
/// is not shown at all.
pub(crate) fn standing(open: usize, locked: usize, may_hide_one: bool) -> Standing {
    match (open, locked) {
        (_, 1..) => Standing::Locked,
        (1.., 0) => Standing::Open,
        (0, 0) if may_hide_one => Standing::MaybeLocked,
        (0, 0) => Standing::Nothing,
    }
}

/// Whether a search with so many open and locked items is one to act on.
pub(crate) fn is_within_the_cap(open: usize, locked: usize) -> bool {
    open.saturating_add(locked) <= MAX_SEARCH_MATCHES
}

/// Which of two items of one name is the older one: the one changed earlier, and of two changed in
/// the same second the one whose path sorts first. So any two programs agree on which one stays.
pub(crate) fn by_age(a: (u64, &str), b: (u64, &str)) -> Ordering {
    a.cmp(&b)
}

/// The type that every secret is sent with. Never a type of text: KWallet turns the bytes of one
/// into a string, which damages a key.
pub(crate) const CONTENT_TYPE: &str = "application/octet-stream";

/// Why the bytes of an item are no secret of ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoSecret {
    /// It has no bytes and is of another type than a secret of ours: the service made the item and
    /// never got the secret. KeePassXC leaves one when it ends a new item's window half way.
    NeverWritten,
    /// It has no bytes. KWallet answers so too for an item whose wallet closed meanwhile.
    Empty,
    /// It is larger than a secret can be, or was sent in another way than the plain one.
    Damaged,
}

/// The secret that a service answered: `value`, sent with `parameters`, which the plain transfer
/// leaves empty, and with its type. It is copied once, into the buffer that wipes itself.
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
