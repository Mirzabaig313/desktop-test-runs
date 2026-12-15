//! The activity the vsync callback calls: a global reference to it and the method it calls,
//! through the raw JNI table.
//!
//! The callback runs on the main thread, from the choreographer's native dispatch, so the thread
//! is attached already and the call needs no attach. The method is `doFrame(long)` of
//! `android.view.Choreographer.FrameCallback`, an interface of the framework that the host's
//! activity implements: the callback runs the same frame work the Java choreographer's callback
//! would, and no method of the host's own is looked up by name (a release build's shrinker does
//! not rename a framework method). Its ID is found once, when the host starts the callback;
//! nothing is looked up or allocated per frame.

use std::ffi::c_void;
use std::ptr;

use jni::sys::{self, JNI_OK};

/// The activity and the method to call on it.
///
/// The fields are raw JNI handles: `vm` is the process's `JavaVM`, `activity` a global
/// reference, `method` the ID of `FrameCallback.doFrame(J)V`. The value is `Copy` and holds
/// nothing that frees: [`Target::release`] deletes the reference, once.
#[derive(Clone, Copy)]
pub(super) struct Target {
    vm: *mut sys::JavaVM,
    activity: sys::jobject,
    method: sys::jmethodID,
}

// SAFETY: a `JavaVM` pointer, a global reference and a method ID are valid on every thread of
// the process; the value is only a set of handles, and every call through them takes the
// calling thread's own `JNIEnv`.
unsafe impl Send for Target {}
// SAFETY: as for `Send`: nothing in it changes.
unsafe impl Sync for Target {}

impl Target {
    /// A target for `activity`, which must implement `android.view.Choreographer.FrameCallback`:
    /// its global reference, the `JavaVM` and the ID of `doFrame(J)V`. `None`, with any Java
    /// exception cleared, when the interface or the method is not found or `activity` does not
    /// implement it.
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

    /// Calls `doFrame(frame_time_ns)` on the activity, on the calling thread, which must be
    /// attached to the VM (the main thread, inside the choreographer's callback). True when it
    /// called; false, with nothing called, when the thread has no `JNIEnv` and when a Java
    /// exception is already pending
    /// (another callback of this dispatch threw: a JNI call with an exception pending is
    /// undefined). A Java exception the call itself throws is left pending for the looper, which
    /// raises it to the thread's uncaught-exception handler (Kotlin never logs, rule 70); this
    /// function makes no further JNI call after it.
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
        // SAFETY: `env` is this thread's, with no exception pending (checked above); `activity`
        // implements the interface `method` belongs to (`Target::new` checked it), the method
        // takes one `long` and returns nothing, and `args` holds that one `long`.
        unsafe {
            ((**env).v1_1.CallVoidMethodA)(env, self.activity, self.method, args.as_ptr());
        }
        true
    }

    /// Deletes the global reference. Without a `JNIEnv` on the calling thread the reference is
    /// kept, which only holds the activity object longer.
    ///
    /// # Safety
    /// `self` came from [`Target::new`] and is released once, with no later [`Target::call`].
    pub(super) unsafe fn release(self) {
        // SAFETY: the target's VM and reference are live (caller).
        if let Some(env) = unsafe { self.env() } {
            // SAFETY: `env` is this thread's, and `activity` is a global reference that
            // is still live (caller).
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
