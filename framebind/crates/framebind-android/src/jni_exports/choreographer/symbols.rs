//! The NDK's choreographer functions, found with `dlsym`.
//!
//! The vsync callback exists from API 33 and the framework runs from API 30, where linking it
//! directly would keep the library from loading. One missing function means the whole table is
//! missing.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

use ndk_sys::{AChoreographer, AChoreographer_vsyncCallback, AChoreographerFrameCallbackData};

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// Bionic's value.
const RTLD_NOW: c_int = 2;

/// Already loaded, as this library links it.
const LIBANDROID: &CStr = c"libandroid.so";

type GetInstance = unsafe extern "C" fn() -> *mut AChoreographer;
type PostVsyncCallback =
    unsafe extern "C" fn(*mut AChoreographer, AChoreographer_vsyncCallback, *mut c_void);
type FrameTimeNanos = unsafe extern "C" fn(*const AChoreographerFrameCallbackData) -> i64;
type TimelinesLength = unsafe extern "C" fn(*const AChoreographerFrameCallbackData) -> usize;
type PreferredTimelineIndex = unsafe extern "C" fn(*const AChoreographerFrameCallbackData) -> usize;
type TimelineExpectedTime =
    unsafe extern "C" fn(*const AChoreographerFrameCallbackData, usize) -> i64;

/// Each with the signature of the NDK's `choreographer.h`.
#[derive(Clone, Copy)]
pub(super) struct Symbols {
    /// Null on a thread without a looper.
    pub(super) get_instance: GetInstance,
    pub(super) post_vsync_callback: PostVsyncCallback,
    pub(super) frame_time_nanos: FrameTimeNanos,
    pub(super) timelines_length: TimelinesLength,
    pub(super) preferred_timeline_index: PreferredTimelineIndex,
    pub(super) timeline_expected_time: TimelineExpectedTime,
}

/// Looked up on the first call. `None` when any is missing.
pub(super) fn symbols() -> Option<&'static Symbols> {
    static SYMBOLS: OnceLock<Option<Symbols>> = OnceLock::new();
    SYMBOLS.get_or_init(load).as_ref()
}

fn load() -> Option<Symbols> {
    // SAFETY: `LIBANDROID` is NUL-terminated. The handle is never closed, so every address found
    // stays valid.
    let handle = unsafe { dlopen(LIBANDROID.as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        return None;
    }
    // SAFETY: `handle` is live, and each field's type is the C signature `choreographer.h` gives
    // the function of that name.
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

/// # Safety
/// `handle` is a live handle from `dlopen`, and `F` is the `extern "C"` function-pointer type with
/// the signature of the function `name`.
unsafe fn find<F: Copy>(handle: *mut c_void, name: &CStr) -> Option<F> {
    const {
        assert!(size_of::<F>() == size_of::<*mut c_void>());
    }
    // SAFETY: `handle` is live and `name` NUL-terminated (caller).
    let address = unsafe { dlsym(handle, name.as_ptr()) };
    if address.is_null() {
        return None;
    }
    // SAFETY: `F` is as wide as a data pointer (checked above), and `address` is a function with
    // its signature (caller).
    Some(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) })
}
