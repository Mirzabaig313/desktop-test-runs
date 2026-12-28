//! The activity the vsync callback calls, through the raw JNI table.
//!
//! The method is `doFrame(long)` of `Choreographer.FrameCallback`. A framework method keeps its
//! name in a shrunk release build. The callback runs on the main thread, which is attached already.

use std::ffi::c_void;
use std::ptr;

use jni::sys::{self, JNI_OK};

/// `Copy`, so nothing is freed on drop: [`Target::release`] deletes the global reference, once.
#[derive(Clone, Copy)]
pub(super) struct Target {
    vm: *mut sys::JavaVM,
    activity: sys::jobject,
    method: sys::jmethodID,
}

// SAFETY: a `JavaVM` pointer, a global reference and a method ID are valid on every thread, and
// every call through them uses the calling thread's own `JNIEnv`.
unsafe impl Send for Target {}
// SAFETY: as for `Send`, and nothing in it changes.
unsafe impl Sync for Target {}

impl Target {
    /// `None`, with any Java exception cleared, when `activity` does not implement
    /// `android.view.Choreographer.FrameCallback`.
    ///
    /// # Safety
    /// `env` is the calling thread's `JNIEnv` with no exception pending, and `activity` a live
    /// local or global reference.
    pub(super) unsafe fn new(env: *mut sys::JNIEnv, activity: sys::jobject) -> Option<Target> {
        // SAFETY: `env` points at the VM's function table, which outlives the call (caller).
        let jni = unsafe { &**env };
        let mut vm: *mut sys::JavaVM = ptr::null_mut();
        // SAFETY: `env` is valid (caller) and `vm` is a place for the pointer.
        if unsafe { (jni.v1_1.GetJavaVM)(env, &mut vm) } != JNI_OK || vm.is_null() {
            return None;
        }
        // SAFETY: `env` is valid with no exception pending (caller); the name is NUL-terminated.
        let class = unsafe {
            (jni.v1_1.FindClass)(env, c"android/view/Choreographer$FrameCallback".as_ptr())
        };
        if class.is_null() {
            // SAFETY: `env` is valid (caller).
            unsafe { (jni.v1_1.ExceptionClear)(env) };
            return None;
        }
        // SAFETY: `env`, `class` and `activity` are live (caller; `class` just found); the name
        // and the signature are NUL-terminated.
        let (implements, method) = unsafe {
            let implements = (jni.v1_1.IsInstanceOf)(env, activity, class);
            let method = (jni.v1_1.GetMethodID)(env, class, c"doFrame".as_ptr(), c"(J)V".as_ptr());
            (jni.v1_1.DeleteLocalRef)(env, class);
            (implements, method)
        };
        if !implements || method.is_null() {
            // SAFETY: `env` is valid (caller).
            unsafe { (jni.v1_1.ExceptionClear)(env) };
            return None;
        }
        // SAFETY: `env` and `activity` are live (caller).
        let global = unsafe { (jni.v1_1.NewGlobalRef)(env, activity) };
        (!global.is_null()).then_some(Target {
            vm,
            activity: global,
            method,
        })
    }

    /// Calls `doFrame(frame_time_ns)` on this thread. False, with nothing called, when the thread
    /// has no `JNIEnv` or an exception is already pending, as a JNI call is undefined then. An
    /// exception that `doFrame` throws stays pending for the looper to raise.
    ///
    /// # Safety
    /// `self` came from [`Target::new`] and has not been released.
    pub(super) unsafe fn call(self, frame_time_ns: i64) -> bool {
        // SAFETY: the target's VM and reference are live (caller).
        let Some(env) = (unsafe { self.env() }) else {
            return false;
        };
        // SAFETY: `env` is this thread's.
        if unsafe { ((**env).v1_2.ExceptionCheck)(env) } != sys::JNI_FALSE {
            return false;
        }
        let args = [sys::jvalue { j: frame_time_ns }];
        // SAFETY: `env` is this thread's with no exception pending. `activity` implements the
        // interface `method` belongs to (`Target::new`), and the method takes one `long` and
        // returns nothing.
        unsafe {
            ((**env).v1_1.CallVoidMethodA)(env, self.activity, self.method, args.as_ptr());
        }
        true
    }

    /// Without a `JNIEnv` on this thread the reference is kept, which only holds the activity
    /// longer.
    ///
    /// # Safety
    /// `self` came from [`Target::new`] and is released once, with no later [`Target::call`].
    pub(super) unsafe fn release(self) {
        // SAFETY: the target's VM and reference are live (caller).
        if let Some(env) = unsafe { self.env() } {
            // SAFETY: `env` is this thread's, and `activity` is a live global reference (caller).
            unsafe { ((**env).v1_1.DeleteGlobalRef)(env, self.activity) };
        }
    }

    /// The calling thread's `JNIEnv`, when it is attached.
    ///
    /// # Safety
    /// `self.vm` is the live `JavaVM`.
    unsafe fn env(self) -> Option<*mut sys::JNIEnv> {
        let mut env: *mut c_void = ptr::null_mut();
        // SAFETY: the VM is live (caller); `env` is a place for the pointer.
        let found = unsafe { ((**self.vm).v1_2.GetEnv)(self.vm, &mut env, sys::JNI_VERSION_1_6) };
        (found == JNI_OK && !env.is_null()).then(|| env.cast())
    }
}
