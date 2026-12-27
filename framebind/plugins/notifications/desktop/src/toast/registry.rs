//! Texts in the user's part of the registry, `HKEY_CURRENT_USER`. Which keys these are is
//! `toast_rules::identity`'s to say.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_NOEXPAND,
    RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegGetValueW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR};

use crate::toast_rules::identity::NoRegistry;

/// Room for a value with its NUL. A longer one counts as none, and is written again: no path that
/// Windows starts a program by is longer.
const MAX_VALUE_UNITS: usize = 32_768;

/// The name of a value for a call: null for a key's default value.
struct ValueName(Option<HSTRING>);

impl ValueName {
    fn new(name: Option<&str>) -> ValueName {
        ValueName(name.map(HSTRING::from))
    }

    /// Valid while this value lives.
    fn as_ptr(&self) -> PCWSTR {
        self.0
            .as_ref()
            .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()))
    }
}

pub(super) fn read(key: &str, value: Option<&str>) -> Option<String> {
    let (key, value) = (HSTRING::from(key), ValueName::new(value));
    let mut units = vec![0_u16; MAX_VALUE_UNITS];
    let mut size = u32::try_from(size_of_val(units.as_slice())).ok()?;
    // SAFETY: `key` and `value` end in a NUL or are null, and live past the call. `units` is a live
    // block of `size` bytes that nothing else uses meanwhile, and `size` is a live `u32` of this
    // frame; the call keeps no pointer. The root is a predefined key, open for the life of the
    // process.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            value.as_ptr(),
            RRF_RT_REG_SZ | RRF_NOEXPAND,
            None,
            Some(units.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let end = units.iter().position(|unit| *unit == 0)?;
    String::from_utf16(&units[..end]).ok()
}

/// A key that is open for a write, closed as this drops.
struct OpenKey(HKEY);

impl OpenKey {
    /// Opens `key`, and makes it with what is above it where it is not there.
    fn make(key: &str) -> Result<OpenKey, NoRegistry> {
        let key = HSTRING::from(key);
        let mut open = HKEY::default();
        // SAFETY: `key` ends in a NUL and lives past the call, and `open` is a live handle of this
        // frame. The other pointers are null, as the page allows.
        let result = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &key,
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &raw mut open,
                None,
            )
        };
        if result != ERROR_SUCCESS {
            return Err(NoRegistry);
        }
        Ok(OpenKey(open))
    }
}

impl Drop for OpenKey {
    fn drop(&mut self) {
        // SAFETY: `make` opened the handle for this value alone. A failure leaves a handle until the
        // process ends.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

pub(super) fn write(key: &str, value: Option<&str>, text: &str) -> Result<(), NoRegistry> {
    let open = OpenKey::make(key)?;
    let value = ValueName::new(value);
    let units = text.encode_utf16().chain([0]);
    let bytes: Vec<u8> = units.flat_map(u16::to_ne_bytes).collect();
    // SAFETY: `open` is a live key with the right to set a value, `value` ends in a NUL or is null
    // and lives past the call, and `bytes` is a text of `REG_SZ` with its NUL, whose length the slice
    // gives.
    let result = unsafe { RegSetValueExW(open.0, value.as_ptr(), None, REG_SZ, Some(&bytes)) };
    if result != ERROR_SUCCESS {
        return Err(NoRegistry);
    }
    Ok(())
}

pub(super) fn remove_key(key: &str) -> Result<(), NoRegistry> {
    // An empty name would be the root itself, with all that is below it.
    if key.is_empty() {
        return Err(NoRegistry);
    }
    // SAFETY: the name ends in a NUL and lives past the call.
    let result = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    if result != ERROR_SUCCESS && result != ERROR_FILE_NOT_FOUND {
        return Err(NoRegistry);
    }
    Ok(())
}
