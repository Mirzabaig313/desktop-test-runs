use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::HSTRING;

use crate::windows_values::{Registry, RegistryText};

/// With the NUL. A longer text counts as not there: the reply keeps 256 bytes at most.
const MAX_REGISTRY_TEXT_UNITS: usize = 512;

pub(crate) struct LocalMachine;

impl Registry for LocalMachine {
    fn read(&self, text: RegistryText) -> Option<Vec<u16>> {
        read_text(text, MAX_REGISTRY_TEXT_UNITS)
    }
}

/// `None` when there is no such text, or it is longer than `max_units`.
fn read_text(text: RegistryText, max_units: usize) -> Option<Vec<u16>> {
    let (key, name) = (HSTRING::from(text.key), HSTRING::from(text.name));
    let mut units = vec![0_u16; max_units];
    let mut size = u32::try_from(size_of_val(units.as_slice())).ok()?;
    // SAFETY: `key` and `name` are NUL-terminated UTF-16 that outlive the call. `units` is a live,
    // initialised buffer of `size` bytes and `size` a live `u32`, both used by nothing else
    // meanwhile. The call writes at most `size` bytes and keeps no pointer. `HKEY_LOCAL_MACHINE` is
    // a predefined key that is always open.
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
