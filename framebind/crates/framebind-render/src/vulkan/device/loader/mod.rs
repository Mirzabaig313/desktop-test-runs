//! The Vulkan loader, found where the system keeps it.
//!
//! On Windows the loader is `vulkan-1.dll`, which the Vulkan runtime installs in the system folder
//! (`System32`). It is loaded from that folder only (`LOAD_LIBRARY_SEARCH_SYSTEM32`, which holds
//! for the libraries it imports too). Windows' default search starts in the program's own folder,
//! so without the flag a `vulkan-1.dll` placed beside the program, in a downloads folder say,
//! would load into it. The library is never freed, as `framebind-windows` never frees
//! `dcomp.dll`, so the `Entry`'s functions stay valid for the whole process.
//!
//! Every other platform loads the loader with `ash::Entry::load`, and the `Entry` keeps the
//! library loaded while it lives.

use crate::backend::RenderError;

#[cfg(all(test, target_os = "windows"))]
mod tests;

/// The refusal when the loader is missing, or lacks `vkGetInstanceProcAddr`.
const NO_LOADER: RenderError = RenderError::Unsupported("vulkan loader");

/// The system's Vulkan loader.
#[cfg(not(target_os = "windows"))]
pub(crate) fn load_entry() -> Result<ash::Entry, RenderError> {
    // SAFETY: the system's Vulkan loader, by the name ash gives it for this platform; the
    // `Entry` keeps the library loaded for as long as it lives (`Gpu` owns it).
    unsafe { ash::Entry::load() }.map_err(|_| NO_LOADER)
}

/// The system's Vulkan loader, `vulkan-1.dll` from the system folder only.
#[cfg(target_os = "windows")]
pub(crate) fn load_entry() -> Result<ash::Entry, RenderError> {
    // SAFETY: the Vulkan runtime's loader, which is built to be loaded into any program.
    let library = unsafe { system32::system_library("vulkan-1.dll") }.ok_or(NO_LOADER)?;
    let functions = ash::StaticFn::load_checked(|name| system32::symbol(library, name));
    let functions = functions.map_err(|_| NO_LOADER)?;
    // SAFETY: `vkGetInstanceProcAddr` is the loader's own, and the loader is never freed
    // (`system_library`), so the function stays valid for every `Entry` made from it.
    Ok(unsafe { ash::Entry::from_static_fn(functions) })
}

#[cfg(target_os = "windows")]
mod system32 {
    use std::ffi::{CStr, c_char, c_void};
    use std::ptr::{self, NonNull};

    /// `LOAD_LIBRARY_SEARCH_SYSTEM32` (`libloaderapi.h`): the library and the libraries it imports
    /// are looked for in the system folder only.
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    // The signatures are those of `libloaderapi.h`: `HMODULE` and `FARPROC` are pointers, `DWORD` a
    // `u32`, `LPCWSTR` a pointer to UTF-16 units and `LPCSTR` one to bytes.
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        /// `HMODULE LoadLibraryExW(LPCWSTR, HANDLE, DWORD)`: null when it fails.
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        /// `FARPROC GetProcAddress(HMODULE, LPCSTR)`: null when the library has no such function.
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *const c_void;
    }

    /// The library `name` from the system folder only, or `None` when it is not there. Its handle
    /// is never freed, so the library stays loaded for the process; a second call only counts it
    /// once more.
    ///
    /// # Safety
    /// The library named in the system folder runs its start-up code in this process: it must be
    /// one built to be loaded into any program (Windows' own libraries and the Vulkan runtime's
    /// loader are).
    pub(super) unsafe fn system_library(name: &str) -> Option<NonNull<c_void>> {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: `wide` is a UTF-16 name ending in a NUL and outlives the call; the caller vouches
        // for the library; the flag keeps a file of the same name elsewhere out.
        let module =
            unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        NonNull::new(module)
    }

    /// The address of `name` in `library`, or null when it has no such function.
    pub(super) fn symbol(library: NonNull<c_void>, name: &CStr) -> *const c_void {
        // SAFETY: `library` is a handle `system_library` gave, never freed, and `name` ends in a
        // NUL; the call only reads them.
        unsafe { GetProcAddress(library.as_ptr(), name.as_ptr()) }
    }
}
