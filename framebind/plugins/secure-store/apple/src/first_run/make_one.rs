//! One folder, made with `mkdir` itself.
//!
//! `std::fs::create_dir` shares its code with `create_dir_all`, which asks for a file's status. An
//! iPhone app that calls either holds `stat`, for which Apple has an app give a reason, and
//! `framebind build` refuses it.

use std::ffi::{CString, c_char, c_int};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// As `std::fs::create_dir`. The system takes the process's mask off them.
const MODE: u16 = 0o777;

unsafe extern "C" {
    /// `int mkdir(const char *path, mode_t mode)` (`sys/stat.h`). `mode_t` is a `__uint16_t` on
    /// Apple systems.
    fn mkdir(path: *const c_char, mode: u16) -> c_int;
}

/// The parent has to be there.
pub(super) fn make_one_folder(path: &Path) -> io::Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `path` ends with a zero byte and outlives the call, which keeps no pointer.
    if unsafe { mkdir(path.as_ptr(), MODE) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
