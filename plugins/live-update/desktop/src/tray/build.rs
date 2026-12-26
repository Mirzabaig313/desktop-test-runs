//! The build of this Windows, from its registry. `GetVersionExW` would answer a program without a
//! manifest for it with an older one.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::w;

/// Room for the build's text with its NUL; a longer one is no build.
const MAX_BUILD_UNITS: usize = 16;

/// The text of `CurrentBuildNumber` without its NUL; `None` when it cannot be read.
pub(super) fn current_build() -> Option<Vec<u16>> {
    let mut units = [0_u16; MAX_BUILD_UNITS];
    let mut size = u32::try_from(size_of_val(&units)).ok()?;
    // SAFETY: the two names are literals with a NUL. `units` is a live block of `size` bytes that
    // nothing else uses meanwhile, and `size` is a live `u32` of this frame; the call keeps no
    // pointer. `HKEY_LOCAL_MACHINE` is a predefined key, open for the life of the process.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(units.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let end = units.iter().position(|unit| *unit == 0)?;
    Some(units[..end].to_vec())
}
