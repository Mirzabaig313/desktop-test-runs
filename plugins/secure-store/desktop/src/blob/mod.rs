//! The file of one secret on Windows, version 1: what is around the encrypted part, for every kind.
//!
//! ```text
//! 0       the version, 01
//! 1       the kind, 01: Windows' encryption for the user
//! 2..6    u32, the lowest byte first: the length B of what follows
//! 6..6+B  the kind's own bytes (`basic`)
//! ```
//!
//! **These bytes are fixed for good:** files of apps in use have them. `blob-vectors.txt` holds one
//! example of each part.
//!
//! **The first two bytes are judged first, whatever the size.** A version above 1, or a kind that
//! this version does not know, was written by a newer version of the app: `UnknownVersion`, and the
//! file is kept. Version 0 and kind 0 are never given out, so a file of zeros, as a power cut can
//! leave one, is `Corrupt`. For what it knows the reader is strict: the file ends where B says.

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::ErrorCode;
use zeroize::Zeroizing;

mod basic;
pub(crate) mod codes;
#[cfg(any(test, fuzzing))]
pub(crate) mod stand_in;

#[cfg(test)]
pub(crate) mod tests;

/// The largest file, in bytes. A larger one of a known kind is `Corrupt` and is not read; a put
/// that would make one is `Unavailable`.
pub(crate) const MAX_BLOB_FILE_BYTES: usize = 32_768;

const VERSION: u8 = 1;

/// The version, the kind and the length.
const HEAD_BYTES: usize = 6;

/// How many bytes at the start of a file say its version and its kind.
pub(crate) const KIND_BYTES: usize = 2;

/// What protects a secret, as its file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Windows' encryption for the user, and nothing more.
    Basic,
}

impl Kind {
    /// The kind of the file that begins with `start`: its first [`KIND_BYTES`], or fewer of a
    /// shorter file.
    pub(crate) fn of(start: &[u8]) -> Result<Kind, ErrorCode> {
        match (start.first(), start.get(1)) {
            (None | Some(0), _) => Err(ErrorCode::Corrupt),
            (Some(&VERSION), None | Some(0)) => Err(ErrorCode::Corrupt),
            (Some(&VERSION), Some(&basic::KIND)) => Ok(Kind::Basic),
            (Some(_), _) => Err(ErrorCode::UnknownVersion),
        }
    }
}

/// Windows' encryption for the signed-in user, and its digest. The bytes of a file are plain
/// functions over it, so every system tests them.
///
/// An error is the system's code as `GetLastError` gives it, or an `NTSTATUS`; [`codes`] says what
/// it means.
pub(crate) trait Protector: Send + Sync + 'static {
    /// `plain` encrypted, to be opened with the same `entropy` only.
    fn protect(&self, plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, u32>;

    /// What [`protect`](Protector::protect) was given. It wipes every other copy that it makes.
    fn unprotect(&self, sealed: &[u8], entropy: &[u8]) -> Result<Zeroizing<Vec<u8>>, u32>;

    /// The SHA-256 of `bytes`.
    fn sha256(&self, bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, u32>;
}

/// Whose secret it is: the app's id in lower case, and the secret's name. Both are bound to the
/// encrypted part, so a file under another name or of another app does not open.
#[derive(Clone, Copy)]
pub(crate) struct Owner<'a> {
    pub(crate) app: &'a str,
    pub(crate) name: &'a str,
}

/// The whole file for `secret`.
pub(crate) fn seal(
    protector: &dyn Protector,
    owner: Owner<'_>,
    secret: &Secret,
) -> Result<Vec<u8>, ErrorCode> {
    let sealed = basic::seal(protector, owner, secret)?;
    let len = u32::try_from(sealed.len()).map_err(|_| ErrorCode::Unavailable)?;
    if sealed.len() > MAX_BLOB_FILE_BYTES - HEAD_BYTES {
        return Err(ErrorCode::Unavailable);
    }
    let mut file = Vec::with_capacity(HEAD_BYTES + sealed.len());
    file.extend_from_slice(&[VERSION, basic::KIND]);
    file.extend_from_slice(&len.to_le_bytes());
    file.extend_from_slice(&sealed);
    Ok(file)
}

/// The secret in `file`, a whole file.
pub(crate) fn open(
    protector: &dyn Protector,
    owner: Owner<'_>,
    file: &[u8],
) -> Result<Secret, ErrorCode> {
    let kind = Kind::of(file)?;
    if file.len() > MAX_BLOB_FILE_BYTES {
        return Err(ErrorCode::Corrupt);
    }
    let after_kind = file.get(KIND_BYTES..).ok_or(ErrorCode::Corrupt)?;
    let (len, sealed) = after_kind
        .split_first_chunk::<4>()
        .ok_or(ErrorCode::Corrupt)?;
    if usize::try_from(u32::from_le_bytes(*len)) != Ok(sealed.len()) {
        return Err(ErrorCode::Corrupt);
    }
    match kind {
        Kind::Basic => basic::open(protector, owner, sealed),
    }
}
