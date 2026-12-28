//! Loads the Vulkan loader.
//!
//! On Windows `vulkan-1.dll` is taken from the system folder only. The default search starts in the
//! program's own folder, where anyone who can place a file could have the program load it.

use crate::backend::RenderError;

#[cfg(all(test, target_os = "windows"))]
mod tests;

/// The loader is missing or has no `vkGetInstanceProcAddr`.
const NO_LOADER: RenderError = RenderError::Unsupported("vulkan loader");

#[cfg(not(target_os = "windows"))]
pub(crate) fn load_entry() -> Result<ash::Entry, RenderError> {
    // SAFETY: this is the system's Vulkan loader, and the `Entry` keeps it loaded.
    unsafe { ash::Entry::load() }.map_err(|_| NO_LOADER)
}

#[cfg(target_os = "windows")]
pub(crate) fn load_entry() -> Result<ash::Entry, RenderError> {
    // SAFETY: the Vulkan runtime's loader is made to be loaded into any program.
    let library = unsafe { system32::system_library("vulkan-1.dll") }.ok_or(NO_LOADER)?;
    let functions = ash::StaticFn::load_checked(|name| system32::symbol(library, name));
    let functions = functions.map_err(|_| NO_LOADER)?;
    // SAFETY: `vkGetInstanceProcAddr` is the loader's own, and the loader is never freed.
    Ok(unsafe { ash::Entry::from_static_fn(functions) })
}

#[cfg(target_os = "windows")]
mod system32 {
    use std::ffi::{CStr, c_char, c_void};
    use std::ptr::{self, NonNull};

    /// Also holds for the libraries that the library imports.
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    // As in `libloaderapi.h`.
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        /// Null when it fails.
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        /// Null when there is no such function.
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *const c_void;
    }

    /// Loads `name` from the system folder. It is never freed.
    ///
    /// # Safety
    /// The library's start-up code can run in this process.
    pub(super) unsafe fn system_library(name: &str) -> Option<NonNull<c_void>> {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: `wide` ends in a NUL and outlives the call. The caller vouches for the library.
        let module =
            unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        NonNull::new(module)
    }

    /// Null when `library` has no such function.
    pub(super) fn symbol(library: NonNull<c_void>, name: &CStr) -> *const c_void {
        // SAFETY: `library` is never freed (`system_library`), and `name` ends in a NUL.
        unsafe { GetProcAddress(library.as_ptr(), name.as_ptr()) }
    }
}
