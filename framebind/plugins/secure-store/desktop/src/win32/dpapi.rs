//! Windows' own calls: its encryption for the signed-in user (DPAPI), its SHA-256 (CNG), and the
//! folder of the user's local app data.
//!
//! **No call shows a window** (`CRYPTPROTECT_UI_FORBIDDEN`), **none encrypts for the whole
//! machine,** and none is given a description, which Windows would keep readable beside the data.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::slice;

use framebind_plugin_secure_store::platform::ErrorCode;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALG_HANDLE, BCryptHash, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
    CryptProtectData, CryptUnprotectData,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::PCWSTR;
use zeroize::{Zeroize, Zeroizing};

use super::code_of;
use crate::blob::Protector;

/// Not a code of Windows': bytes too long for a call. No file and no secret is.
const TOO_LONG: u32 = u32::MAX;

/// Not one either: a folder that Windows gave with no whole path.
const NO_PATH: u32 = u32::MAX - 1;

/// Windows' encryption for the signed-in user.
pub(crate) struct Dpapi;

impl Protector for Dpapi {
    fn protect(&self, plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, u32> {
        let (plain, entropy) = (input(plain)?, input(entropy)?);
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `plain` and `entropy` name slices that the caller lends past this call, with
        // their lengths; the call reads them and writes to neither ("pDataIn", "pOptionalEntropy").
        // The description, the reserved value and the prompt are null, which the call allows.
        // `output` is a live value of this frame that the call fills.
        let done = unsafe {
            CryptProtectData(
                &raw const plain,
                PCWSTR::null(),
                Some(&raw const entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &raw mut output,
            )
        };
        done.map_err(|error| code_of(&error))?;
        // SAFETY: the call succeeded, so `output` is a block that it made and that is ours to free.
        let block = unsafe { LocalBlock::new(&output) };
        Ok(block.bytes().to_vec())
    }

    fn unprotect(&self, sealed: &[u8], entropy: &[u8]) -> Result<Zeroizing<Vec<u8>>, u32> {
        let (sealed, entropy) = (input(sealed)?, input(entropy)?);
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: as in `protect`. The place for the description is null, so the call makes none
        // that would have to be freed.
        let done = unsafe {
            CryptUnprotectData(
                &raw const sealed,
                None,
                Some(&raw const entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &raw mut output,
            )
        };
        // After a failure `output` is not read: only a success says that it holds a block.
        done.map_err(|error| code_of(&error))?;
        // SAFETY: the call succeeded, so `output` is a block that it made and that is ours to free.
        let block = unsafe { LocalBlock::new(&output) };
        Ok(Zeroizing::new(block.bytes().to_vec()))
    }

    fn sha256(&self, bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, u32> {
        if u32::try_from(bytes.len()).is_err() {
            return Err(TOO_LONG);
        }
        let mut digest = Zeroizing::new([0; 32]);
        // SAFETY: the algorithm is one of CNG's fixed values, which need no opening and no closing.
        // The bindings pass both slices with their lengths, `bytes` to read and `digest`, a live
        // array of the digest's size, to write.
        let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, digest.as_mut()) };
        // An `NTSTATUS`: every one that is not 0 is taken for a failure.
        if status.0 == 0 {
            Ok(digest)
        } else {
            Err(status.0.cast_unsigned())
        }
    }
}

/// `bytes` as a call takes them. The pointer is to be read only.
fn input(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB, u32> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| TOO_LONG)?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

/// A block that Windows made for an output. Its drop wipes it, on every way out, and frees it.
struct LocalBlock {
    /// `None` for an output of no bytes at a null pointer.
    start: Option<NonNull<u8>>,
    len: usize,
}

impl LocalBlock {
    /// Takes the block of `output`.
    ///
    /// # Safety
    ///
    /// `output` was filled by a call that succeeded: its pointer is null, or is to a block of
    /// `cbData` initialised bytes from `LocalAlloc` that nothing else uses or frees.
    unsafe fn new(output: &CRYPT_INTEGER_BLOB) -> LocalBlock {
        let start = NonNull::new(output.pbData);
        LocalBlock {
            start,
            len: match start {
                Some(_) => output.cbData as usize,
                None => 0,
            },
        }
    }

    fn bytes(&self) -> &[u8] {
        let start = self.start.unwrap_or(NonNull::dangling());
        // SAFETY: `new`'s caller says that `start` has `len` initialised bytes; with no block the
        // length is 0, for which any aligned pointer that is not null is good. Nothing writes to
        // the block while this borrow of its one owner lives.
        unsafe { slice::from_raw_parts(start.as_ptr(), self.len) }
    }
}

impl Drop for LocalBlock {
    fn drop(&mut self) {
        let Some(start) = self.start else {
            return;
        };
        // SAFETY: as in `bytes`, and this value is the block's one owner, borrowed for its drop.
        unsafe { slice::from_raw_parts_mut(start.as_ptr(), self.len) }.zeroize();
        #[cfg(test)]
        super::tests::before_free(self.bytes());
        // SAFETY: the block is from `LocalAlloc` (`new`), this is its last use, and it is freed
        // once, here. A failure leaves nothing to do.
        let _ = unsafe { LocalFree(Some(HLOCAL(start.as_ptr().cast()))) };
    }
}

/// The folder of the user's local app data, as Windows says it now. This crate reads no variable
/// for it, but Windows does: a program that is started with another `USERPROFILE` is given
/// the folder below that one.
pub(crate) fn local_app_data() -> Result<PathBuf, ErrorCode> {
    known_folder().map_err(|_| ErrorCode::Unavailable)
}

/// The same, or the code of the call.
pub(super) fn known_folder() -> Result<PathBuf, u32> {
    // SAFETY: the folder's id is a constant that lives for ever, and no token means this process's
    // user. The call's page has the caller free its text on a failure too. The `windows` crate drops
    // that pointer, so a text there would stay until the process ends.
    let found = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) };
    let text = found.map_err(|error| code_of(&error))?;
    // SAFETY: the call succeeded, so `text` is a text with an ending zero that nothing else writes.
    let path = PathBuf::from(OsString::from_wide(unsafe { text.as_wide() }));
    // SAFETY: `text` is the call's own block, which its page tells the caller to free with this
    // function. It is freed once, here, after `path` took a copy, and not used again.
    unsafe { CoTaskMemFree(Some(text.as_ptr().cast_const().cast())) };
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(NO_PATH)
    }
}
