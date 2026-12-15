//! Writes to logcat under the `Framebind` tag. Only frame statistics and error
//! kinds are logged; never user data.

use std::ffi::{CStr, CString, c_int};

// `__android_log_write` lives in liblog, which ndk-sys does not link.
#[link(name = "log")]
unsafe extern "C" {}

const TAG: &CStr = c"Framebind";

pub fn info(line: &str) {
    write(ndk_sys::android_LogPriority::ANDROID_LOG_INFO, line);
}

pub fn error(line: &str) {
    write(ndk_sys::android_LogPriority::ANDROID_LOG_ERROR, line);
}

/// Writes an error line that is already a C string, so nothing is copied or allocated; the panic
/// hook uses it from inside a panic.
pub fn error_c(line: &CStr) {
    write_c(ndk_sys::android_LogPriority::ANDROID_LOG_ERROR, line);
}

fn write(priority: ndk_sys::android_LogPriority, line: &str) {
    // Our lines never contain NUL; drop any rather than lose the line.
    let Ok(text) = CString::new(line.replace('\0', "")) else {
        return;
    };
    write_c(priority, &text);
}

fn write_c(priority: ndk_sys::android_LogPriority, line: &CStr) {
    let priority = c_int::try_from(priority.0).unwrap_or(c_int::MAX);
    // SAFETY: both pointers come from `CStr`s, so they are NUL-terminated, and both strings outlive
    // the call; `__android_log_write` copies what it needs and keeps neither pointer.
    unsafe {
        ndk_sys::__android_log_write(priority, TAG.as_ptr(), line.as_ptr());
    }
}
