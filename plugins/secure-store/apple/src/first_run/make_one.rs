//! One folder, made with `mkdir` itself.
//!
//! `std::fs::create_dir` is one function with the one that makes the folders above too, and that one
//! asks for a file's status. So an iPhone app that calls either holds `stat`, which is on Apple's
//! list of calls that an app has to give a reason for, and `framebind build` refuses it.

use std::ffi::{CString, c_char, c_int};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The rights `std::fs::create_dir` asks for. The system takes the process's mask off them.
const MODE: u16 = 0o777;

unsafe extern "C" {
    /// `int mkdir(const char *path, mode_t mode)` (`usr/include/sys/stat.h`); `mode_t` is a
    /// `__uint16_t` on Apple systems (`usr/include/sys/_types.h`).
    fn mkdir(path: *const c_char, mode: u16) -> c_int;
}

/// Makes the folder at `path`. The folder above has to be there.
pub(super) fn make_one_folder(path: &Path) -> io::Result<()> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `path` ends with a zero byte and outlives the call, which keeps no pointer.
    if unsafe { mkdir(path.as_ptr(), MODE) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
