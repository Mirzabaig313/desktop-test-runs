//! Kind `01`, the basic protection: what `CryptProtectData` encrypts, and what it binds it to. All
//! numbers have their lowest byte first, and no text has an ending zero.
//!
//! ```text
//! encrypted     H, u16 length of N, N, u32 length of S, S
//! H             SHA-256 of: "framebind.secure_store.digest", 00, 01, 01, u16 length of A, A,
//!               u16 length of N, N, u32 length of S, S
//! the entropy   "framebind.secure_store", 00, 01, 01, u16 length of A, A, u16 length of N, N
//! ```
//!
//! A is the app's id in lower case, N the secret's name, S the secret.
//!
//! **Why a digest:** Microsoft writes that `CryptUnprotectData` can succeed with a changed output.
//! The digest finds that, so what opens is the secret that was stored, for this name and this app.
//! It does not cover Windows' own block. The check of that block begins behind its first 20 bytes,
//! by an open program that reads it (impacket's `dpapi.py`): a version and the 16 bytes of a
//! provider's id. On Windows a file opened with the first byte of that id changed, as the same secret.
//! **The digest proves no author,** and the entropy is no secret: a program of the
//! same user can work out both and write a file that opens.

use framebind_plugin_secure_store::platform::ErrorCode;
use framebind_plugin_secure_store::{MAX_SECRET_BYTES, Secret};
use zeroize::Zeroizing;

use super::{Owner, Protector, codes};

/// The byte of this kind.
pub(super) const KIND: u8 = 1;

/// What the digest begins with, with the version and the kind at its end.
const DIGEST_START: &[u8] = b"framebind.secure_store.digest\x00\x01\x01";

/// What the entropy begins with, with the version and the kind at its end.
const ENTROPY_START: &[u8] = b"framebind.secure_store\x00\x01\x01";

const DIGEST_BYTES: usize = 32;

/// The encrypted part of a file for `secret`.
pub(super) fn seal(
    protector: &dyn Protector,
    owner: Owner<'_>,
    secret: &Secret,
) -> Result<Vec<u8>, ErrorCode> {
    let digest = digest(protector, owner, secret.expose())?;
    let plain = plain(&digest, owner, secret.expose())?;
    let sealed = protector.protect(&plain, &entropy(owner)?);
    sealed.map_err(codes::while_sealing)
}

/// The secret in `sealed`. What does not fit exactly is `Corrupt`.
pub(super) fn open(
    protector: &dyn Protector,
    owner: Owner<'_>,
    sealed: &[u8],
) -> Result<Secret, ErrorCode> {
    let plain = protector
        .unprotect(sealed, &entropy(owner)?)
        .map_err(codes::while_opening)?;
    let (found, secret) = read(&plain, owner.name).ok_or(ErrorCode::Corrupt)?;
    if *found != *digest(protector, owner, secret)? {
        return Err(ErrorCode::Corrupt);
    }
    Ok(Secret::new(Zeroizing::new(secret.to_vec())))
}

/// The digest and the secret in `plain`; `None` when a length does not fit, for another name than
/// `name`, and for a secret of a size that none has.
fn read<'a>(plain: &'a [u8], name: &str) -> Option<(&'a [u8; DIGEST_BYTES], &'a [u8])> {
    let (digest, rest) = plain.split_first_chunk::<DIGEST_BYTES>()?;
    let (len, rest) = rest.split_first_chunk::<2>()?;
    let (found, rest) = rest.split_at_checked(u16::from_le_bytes(*len).into())?;
    let (len, secret) = rest.split_first_chunk::<4>()?;
    let has_its_length = usize::try_from(u32::from_le_bytes(*len)) == Ok(secret.len());
    let is_whole = has_its_length
        && found == name.as_bytes()
        && (1..=MAX_SECRET_BYTES).contains(&secret.len());
    is_whole.then_some((digest, secret))
}

/// H.
pub(super) fn digest(
    protector: &dyn Protector,
    owner: Owner<'_>,
    secret: &[u8],
) -> Result<Zeroizing<[u8; DIGEST_BYTES]>, ErrorCode> {
    let input = digest_input(owner, secret)?;
    // No code of the digest says that the file is damaged.
    protector.sha256(&input).map_err(|_| ErrorCode::Unavailable)
}

pub(super) fn digest_input(
    owner: Owner<'_>,
    secret: &[u8],
) -> Result<Zeroizing<Vec<u8>>, ErrorCode> {
    Ok(joined(&[
        DIGEST_START,
        &u16_length(owner.app)?,
        owner.app.as_bytes(),
        &u16_length(owner.name)?,
        owner.name.as_bytes(),
        &u32_length(secret)?,
        secret,
    ]))
}

/// What is encrypted.
pub(super) fn plain(
    digest: &[u8; DIGEST_BYTES],
    owner: Owner<'_>,
    secret: &[u8],
) -> Result<Zeroizing<Vec<u8>>, ErrorCode> {
    Ok(joined(&[
        digest,
        &u16_length(owner.name)?,
        owner.name.as_bytes(),
        &u32_length(secret)?,
        secret,
    ]))
}

pub(super) fn entropy(owner: Owner<'_>) -> Result<Zeroizing<Vec<u8>>, ErrorCode> {
    Ok(joined(&[
        ENTROPY_START,
        &u16_length(owner.app)?,
        owner.app.as_bytes(),
        &u16_length(owner.name)?,
        owner.name.as_bytes(),
    ]))
}

/// `parts` in one buffer that has its size from the start, so it never grows and leaves a copy.
fn joined(parts: &[&[u8]]) -> Zeroizing<Vec<u8>> {
    let len = parts.iter().map(|part| part.len()).sum();
    let mut all = Zeroizing::new(Vec::with_capacity(len));
    for part in parts {
        all.extend_from_slice(part);
    }
    all
}

/// The engine and the app id's rule have bounded every length, so the error is never seen.
fn u16_length(text: &str) -> Result<[u8; 2], ErrorCode> {
    let len = u16::try_from(text.len()).map_err(|_| ErrorCode::Unavailable)?;
    Ok(len.to_le_bytes())
}

fn u32_length(bytes: &[u8]) -> Result<[u8; 4], ErrorCode> {
    let len = u32::try_from(bytes.len()).map_err(|_| ErrorCode::Unavailable)?;
    Ok(len.to_le_bytes())
}
