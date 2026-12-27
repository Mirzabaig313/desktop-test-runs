//! What a code of Windows' encryption means. A closed list: a code that is not on it is
//! `Unavailable`, which an app may try again, and never one of the final answers.

use framebind_plugin_secure_store::platform::ErrorCode;

/// `ERROR_INVALID_DATA`.
pub(crate) const INVALID_DATA: u32 = 13;

/// `ERROR_INVALID_PARAMETER`.
pub(crate) const INVALID_PARAMETER: u32 = 87;

/// `NTE_BAD_KEY_STATE`: the user's master key cannot be opened. Seen after an administrator set a
/// new password, with the key's file away, and for a file of another user.
pub(crate) const BAD_KEY_STATE: u32 = 0x8009_000B;

/// The upper half of an `HRESULT` that carries a Win32 error.
#[cfg(any(target_os = "windows", test))]
const WIN32_FACILITY: u32 = 0x8007;

/// The code as `GetLastError` gave it, from the `HRESULT` that the bindings make of it.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn of_hresult(hresult: i32) -> u32 {
    let code = hresult.cast_unsigned();
    if code >> 16 == WIN32_FACILITY {
        code & 0xFFFF
    } else {
        code
    }
}

/// For `CryptUnprotectData`. Microsoft names 13 and 87 for damaged data.
pub(super) fn while_opening(code: u32) -> ErrorCode {
    match code {
        INVALID_DATA | INVALID_PARAMETER => ErrorCode::Corrupt,
        BAD_KEY_STATE => ErrorCode::KeyLost,
        _ => ErrorCode::Unavailable,
    }
}

/// For `CryptProtectData`: nothing is stored then, so no code says anything about a stored secret.
pub(super) fn while_sealing(_: u32) -> ErrorCode {
    ErrorCode::Unavailable
}
