//! The registry's file types, below `HKEY_CLASSES_ROOT`: `.ext` with its value `Content Type`, and
//! `MIME\Database\Content Type\<type>` with its value `Extension`. Microsoft names the second key
//! without describing it.

use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegEnumKeyExW, RegGetValueW,
};
use windows::core::{PCWSTR, PWSTR, w};
use zeroize::Zeroizing;

use crate::filter::{ClassKey, MAX_KEY_UNITS, read_type, with_nul};

const DATABASE: &str = r"MIME\Database\Content Type\";

/// With the NUL. An extension can be longer than any type the reply takes.
const MAX_VALUE_UNITS: usize = MAX_KEY_UNITS + 1;

pub(super) fn class_key_at(index: u32) -> ClassKey {
    let mut name = [0_u16; MAX_KEY_UNITS + 1];
    let mut len = u32::try_from(name.len()).expect("a key's name is short");
    // SAFETY: `name` has room for `len` units and `len` is a live `u32`. The call keeps no pointer.
    // The key is a predefined one that is always open.
    let result = unsafe {
        RegEnumKeyExW(
            HKEY_CLASSES_ROOT,
            index,
            Some(PWSTR(name.as_mut_ptr())),
            &raw mut len,
            None,
            None,
            None,
            None,
        )
    };
    if result == ERROR_NO_MORE_ITEMS {
        return ClassKey::End;
    }
    // The length is without the NUL.
    let name = usize::try_from(len).ok().and_then(|len| name.get(..len));
    match name {
        Some(name) if result == ERROR_SUCCESS => ClassKey::Named(name.to_vec()),
        _ => ClassKey::Unreadable,
    }
}

/// `extension` starts with its dot.
pub(super) fn type_of(extension: &[u16]) -> Option<Zeroizing<String>> {
    if extension.len() > MAX_KEY_UNITS {
        return None;
    }
    // Part of the picked file's name: allocated at its full size, as a buffer that grows frees its
    // old block unwiped.
    let mut key = Zeroizing::new(Vec::with_capacity(extension.len() + 1));
    key.extend_from_slice(extension);
    key.push(0);
    read_type(&read_text(&key, w!("Content Type"))?)
}

pub(super) fn extension_of(mime_type: &str) -> Option<Vec<u16>> {
    let key = with_nul(&format!("{DATABASE}{mime_type}"));
    read_text(&key, w!("Extension")).map(|extension| extension.to_vec())
}

/// The text of `value` below `key`, without its NUL. Both names end in a NUL. `None` when it is not
/// there, is not text or is over [`MAX_VALUE_UNITS`].
fn read_text(key: &[u16], value: PCWSTR) -> Option<Zeroizing<Vec<u16>>> {
    debug_assert_eq!(key.last(), Some(&0));
    let mut units = Zeroizing::new(vec![0_u16; MAX_VALUE_UNITS]);
    let mut size = u32::try_from(size_of_val(units.as_slice())).ok()?;
    // SAFETY: `key` and `value` are NUL-terminated UTF-16 that outlive the call. `units` is a live
    // buffer of `size` bytes and `size` a live `u32`, both used by nothing else meanwhile. The call
    // keeps no pointer.
    let result = unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            PCWSTR(key.as_ptr()),
            value,
            RRF_RT_REG_SZ,
            None,
            Some(units.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    units.truncate(usize::try_from(size).ok()? / size_of::<u16>());
    if let Some(end) = units.iter().position(|unit| *unit == 0) {
        units.truncate(end);
    }
    Some(units)
}
