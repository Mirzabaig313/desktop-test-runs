//! The registry of the machine, read with `RegGetValueW`.
//!
//! The call is given a buffer of this module's own and its size in bytes, writes at most that much
//! into it, and keeps no pointer after it returns.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::HSTRING;

use crate::windows_values::{Registry, RegistryText};

/// The longest text read, in UTF-16 units with its NUL. A longer one counts as not there: the
/// plugin's reply takes 256 bytes of it at most.
const MAX_REGISTRY_TEXT_UNITS: usize = 512;

/// `HKEY_LOCAL_MACHINE`.
pub(crate) struct LocalMachine;

impl Registry for LocalMachine {
    fn read(&self, text: RegistryText) -> Option<Vec<u16>> {
        read_text(text, MAX_REGISTRY_TEXT_UNITS)
    }
}

/// The units stored as `text`; `None` when there is no such text, or one of over `max_units`.
fn read_text(text: RegistryText, max_units: usize) -> Option<Vec<u16>> {
    let (key, name) = (HSTRING::from(text.key), HSTRING::from(text.name));
    let mut units = vec![0_u16; max_units];
    let mut size = u32::try_from(size_of_val(units.as_slice())).ok()?;
    // SAFETY: `key` and `name` are NUL-terminated UTF-16 that live past the call.
    // `units` is a live, aligned and initialised block of `size` bytes that nothing else uses
    // meanwhile, and `size` is a live `u32` of this frame. `HKEY_LOCAL_MACHINE` is a predefined
    // key, open for the life of the process.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &key,
            &name,
            RRF_RT_REG_SZ,
            None,
            Some(units.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let read = usize::try_from(size).ok()? / size_of::<u16>();
    units.truncate(read);
    Some(units)
}

#[cfg(test)]
mod tests;
