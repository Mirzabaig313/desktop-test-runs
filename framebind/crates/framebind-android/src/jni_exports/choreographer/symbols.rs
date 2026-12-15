//! The NDK choreographer calls the vsync callback needs, found once with `dlsym`.
//!
//! The vsync callback and its frame timelines exist from API 33, and the host's minimum is 30,
//! so linking them directly would stop the library from loading on API 30 to 32 (an undefined
//! symbol is bound when the library loads). `AChoreographer_getInstance` (API 24) is in the
//! stubs of platform 30, which the library links against, so it could link directly; it is
//! found the same way because only the API 33 path uses it, and that path takes its functions
//! from one table that is whole or absent. All six are looked up in `libandroid.so` once: one
//! missing, or a library that cannot be opened, means the old path (Java's
//! `Choreographer.postFrameCallback`).

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

use ndk_sys::{AChoreographer, AChoreographer_vsyncCallback, AChoreographerFrameCallbackData};

unsafe extern "C" {
    /// Bionic's `dlopen`: the handle of the library `filename` names, loaded when it is not.
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    /// Bionic's `dlsym`: the address of `symbol` in the library `handle` names, or null.
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// Bionic's `RTLD_NOW`: bind every symbol when the library is opened.
const RTLD_NOW: c_int = 2;

/// The library of the NDK's choreographer. It is already loaded in the process (this library
/// links `libandroid`), so opening it gives its handle and loads nothing.
const LIBANDROID: &CStr = c"libandroid.so";

type GetInstance = unsafe extern "C" fn() -> *mut AChoreographer;
type PostVsyncCallback =
    unsafe extern "C" fn(*mut AChoreographer, AChoreographer_vsyncCallback, *mut c_void);
type FrameTimeNanos = unsafe extern "C" fn(*const AChoreographerFrameCallbackData) -> i64;
type TimelinesLength = unsafe extern "C" fn(*const AChoreographerFrameCallbackData) -> usize;
type PreferredTimelineIndex = unsafe extern "C" fn(*const AChoreographerFrameCallbackData) -> usize;
type TimelineExpectedTime =
    unsafe extern "C" fn(*const AChoreographerFrameCallbackData, usize) -> i64;

/// The six functions, each with the signature of the NDK's header.
#[derive(Clone, Copy)]
pub(super) struct Symbols {
    /// `AChoreographer_getInstance`: the calling thread's choreographer, null without a looper.
    pub(super) get_instance: GetInstance,
    /// `AChoreographer_postVsyncCallback`.
    pub(super) post_vsync_callback: PostVsyncCallback,
    /// `AChoreographerFrameCallbackData_getFrameTimeNanos`.
    pub(super) frame_time_nanos: FrameTimeNanos,
    /// `AChoreographerFrameCallbackData_getFrameTimelinesLength`.
    pub(super) timelines_length: TimelinesLength,
    /// `AChoreographerFrameCallbackData_getPreferredFrameTimelineIndex`.
    pub(super) preferred_timeline_index: PreferredTimelineIndex,
    /// `AChoreographerFrameCallbackData_getFrameTimelineExpectedPresentationTimeNanos`.
    pub(super) timeline_expected_time: TimelineExpectedTime,
}

/// The symbols, looked up on the first call and kept: `None` when any is missing.
pub(super) fn symbols() -> Option<&'static Symbols> {
    static SYMBOLS: OnceLock<Option<Symbols>> = OnceLock::new();
    SYMBOLS.get_or_init(load).as_ref()
}

fn load() -> Option<Symbols> {
    // SAFETY: `LIBANDROID` is a NUL-terminated string. The handle is never closed: the library
    // stays loaded for the life of the process, so every address found in it stays valid.
    let handle = unsafe { dlopen(LIBANDROID.as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        return None;
    }
    // SAFETY: `handle` is a live library handle, and each field's type is the C signature the
    // NDK's `choreographer.h` gives the function of that name (`find`'s duty).
    unsafe {
        Some(Symbols {
            get_instance: find(handle, c"AChoreographer_getInstance")?,
            post_vsync_callback: find(handle, c"AChoreographer_postVsyncCallback")?,
            frame_time_nanos: find(handle, c"AChoreographerFrameCallbackData_getFrameTimeNanos")?,
            timelines_length: find(
                handle,
                c"AChoreographerFrameCallbackData_getFrameTimelinesLength",
            )?,
            preferred_timeline_index: find(
                handle,
                c"AChoreographerFrameCallbackData_getPreferredFrameTimelineIndex",
            )?,
            timeline_expected_time: find(
                handle,
                c"AChoreographerFrameCallbackData_getFrameTimelineExpectedPresentationTimeNanos",
            )?,
        })
    }
}

/// The function `name` in the library `handle` names, as the pointer type `F`; `None` when it
/// has no such symbol.
///
/// # Safety
/// `handle` is a live handle from `dlopen`, and `F` is the `extern "C"` function-pointer type
/// with the signature the library gives the function: calling the result with another is
/// undefined behaviour.
unsafe fn find<F: Copy>(handle: *mut c_void, name: &CStr) -> Option<F> {
    const {
        assert!(size_of::<F>() == size_of::<*mut c_void>());
    }
    // SAFETY: `handle` is live and `name` NUL-terminated (caller).
    let address = unsafe { dlsym(handle, name.as_ptr()) };
    if address.is_null() {
        return None;
    }
    // SAFETY: `F` is a function pointer, as wide as a data pointer (checked above), and
    // `address` is the function's address (caller's duty: the signature).
    Some(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) })
}
