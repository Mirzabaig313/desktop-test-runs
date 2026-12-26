//! The registry's file types, below `HKEY_CLASSES_ROOT`: `.ext` with its value `Content Type`
//! ("File Types", Microsoft's page), and `MIME\Database\Content Type\<type>` with its value
//! `Extension`, a key Microsoft's "Merged View of HKEY_CLASSES_ROOT" names without describing it.

use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegEnumKeyExW, RegGetValueW,
};
use windows::core::{PCWSTR, PWSTR, w};
use zeroize::Zeroizing;

use crate::filter::{ClassKey, MAX_KEY_UNITS, read_type, with_nul};

/// The key of the MIME database's types.
const DATABASE: &str = r"MIME\Database\Content Type\";

/// Room for a value with its NUL: an extension is longer than any type the wire takes.
const MAX_VALUE_UNITS: usize = MAX_KEY_UNITS + 1;

/// The name of the key at `index` below the classes' root.
pub(super) fn class_key_at(index: u32) -> ClassKey {
    let mut name = [0_u16; MAX_KEY_UNITS + 1];
    let mut len = u32::try_from(name.len()).expect("a key's name is short");
    // SAFETY: `name` has room for `len` units and `len` is a live `u32`, both this frame's; the
    // call keeps no pointer. The key is a predefined one, open for the life of the process.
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

/// The `Content Type` of `extension`, which starts with its dot.
pub(super) fn type_of(extension: &[u16]) -> Option<Zeroizing<String>> {
    if extension.len() > MAX_KEY_UNITS {
        return None;
    }
    // A part of the picked file's name: the whole room at once, and wiped.
    let mut key = Zeroizing::new(Vec::with_capacity(extension.len() + 1));
    key.extend_from_slice(extension);
    key.push(0);
    read_type(&read_text(&key, w!("Content Type"))?)
}

/// The extension the MIME database names for `mime_type`.
pub(super) fn extension_of(mime_type: &str) -> Option<Vec<u16>> {
    let key = with_nul(&format!("{DATABASE}{mime_type}"));
    read_text(&key, w!("Extension")).map(|extension| extension.to_vec())
}

/// The text of `value`, which ends in a NUL, below the classes' root's `key`, which ends in one
/// too; without its NUL. `None` when it is not there, is no text or is over [`MAX_VALUE_UNITS`].
fn read_text(key: &[u16], value: PCWSTR) -> Option<Zeroizing<Vec<u16>>> {
    debug_assert_eq!(key.last(), Some(&0));
    let mut units = Zeroizing::new(vec![0_u16; MAX_VALUE_UNITS]);
    let mut size = u32::try_from(size_of_val(units.as_slice())).ok()?;
    // SAFETY: `key` and `value` are UTF-16 with a NUL at their end that live past the call.
    // `units` is a live block of `size` bytes that nothing else uses meanwhile, and `size` is a
    // live `u32` of this frame; the call keeps no pointer.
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
