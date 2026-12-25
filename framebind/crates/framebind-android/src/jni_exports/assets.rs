//! The JNI export that hands the app's `AssetManager` to Rust, and the global reference that
//! keeps it alive while the asset reader (`crate::assets`) uses its native manager.
//!
//! `nativeSetAssets` runs once, on the main thread, right after `nativeCreate`. It checks what
//! Kotlin sent before it uses it (a live host, a non-null `android.content.res.AssetManager`,
//! no reader installed yet), takes a global reference, asks `AAssetManager_fromJava` for the
//! native manager (`asset_manager_jni.h:36-41`: the Java object must outlive its use) and
//! installs the reader on the app. The host keeps the one [`HeldAssets`]; its drop, on the main
//! thread at `nativeDestroy`, closes the reader, waits for the reads inside the NDK's calls and
//! deletes the reference. [`JavaAssets`] holds raw JNI handles, so `HeldAssets` is `!Send` and
//! cannot move to a pool thread.

use std::ffi::c_void;
use std::ptr::{self, NonNull};

use jni::EnvUnowned;
use jni::objects::{JClass, JObject};
use jni::sys::{self, JNI_OK, jlong};

use super::{App, app, guarded};
use crate::assets::plan::{SetAssetsRefusal, check_set_assets};
use crate::assets::{NdkAssets, Owner, Reference};
use crate::logcat;

/// The host's one owner of its asset reader.
pub(super) type HeldAssets = Owner<NdkAssets, JavaAssets>;

/// Main thread, once, after `nativeCreate`. Installs the reader of the APK's `assets/` folder
/// over `assets` on the host `host` names. A handle with no live host, a null object, an object
/// that is not an `AssetManager`, a host that holds a reader already and a failure to take the
/// reference or the native manager each install nothing and log one fixed line
/// (`SetAssetsRefusal::log_line`).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeSetAssets<'caller>(
    env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    assets: JObject<'caller>,
) {
    guarded("nativeSetAssets", (), || {
        let mut held = app(host);
        // SAFETY: `install`'s duty: the env is this call's, on the thread the JVM called it on,
        // with no Java exception pending (this export makes its first JNI call there), and
        // `assets` is this call's argument, null or a live local reference.
        let installed = unsafe { install(env.as_raw(), held.as_deref_mut(), assets.as_raw()) };
        if let Err(refusal) = installed {
            logcat::error(refusal.log_line());
        }
    });
}

/// The checks of `nativeSetAssets`, then the reader made over `object` and installed on `app`.
///
/// # Safety
///
/// `env` is the calling thread's `JNIEnv` with no exception pending, and `object` is null or a
/// live reference.
unsafe fn install(
    env: *mut sys::JNIEnv,
    app: Option<&mut App>,
    object: sys::jobject,
) -> Result<(), SetAssetsRefusal> {
    check_set_assets(
        app.as_ref().map(|app| app.assets.is_some()),
        object.is_null(),
        // SAFETY: the caller's duty for `env`; `check_set_assets` calls this only for a
        // non-null `object`, which is then live (the caller's duty).
        || unsafe { is_asset_manager(env, object) },
    )?;
    // `check_set_assets` refused `None` above.
    let app = app.ok_or(SetAssetsRefusal::DeadHost)?;
    // SAFETY: the caller's duty for `env` and `object`; `object` is a non-null
    // `AssetManager` (checked above).
    let owner = unsafe { take_manager(env, object) }?;
    app.host
        .core_mut()
        .app_mut()
        .set_asset_reader(Some(owner.reader()));
    app.assets = Some(owner);
    Ok(())
}

/// Whether `object` is an `android.content.res.AssetManager`. False, with the exception
/// cleared, when the class is not found.
///
/// # Safety
///
/// `env` is the calling thread's `JNIEnv` with no exception pending, and `object` a live,
/// non-null reference.
unsafe fn is_asset_manager(env: *mut sys::JNIEnv, object: sys::jobject) -> bool {
    // SAFETY: `env` points at the VM's function table, which outlives the call (caller).
    let jni = unsafe { &**env };
    // SAFETY: `env` is valid with no exception pending (caller); the name is NUL-terminated.
    let class = unsafe { (jni.v1_1.FindClass)(env, c"android/content/res/AssetManager".as_ptr()) };
    if class.is_null() {
        // SAFETY: `env` is valid (caller).
        unsafe { (jni.v1_1.ExceptionClear)(env) };
        return false;
    }
    // SAFETY: `env`, `object` (caller) and `class` (just found, non-null) are live; the local
    // reference to the class is deleted once, after its last use.
    unsafe {
        let is = (jni.v1_1.IsInstanceOf)(env, object, class);
        (jni.v1_1.DeleteLocalRef)(env, class);
        is
    }
}

/// A global reference to `object` and the reader's owner over its native manager.
///
/// # Safety
///
/// `env` is the calling thread's `JNIEnv` with no exception pending, and `object` a live,
/// non-null reference to an `android.content.res.AssetManager`.
unsafe fn take_manager(
    env: *mut sys::JNIEnv,
    object: sys::jobject,
) -> Result<HeldAssets, SetAssetsRefusal> {
    // SAFETY: `env` points at the VM's function table, which outlives the call (caller).
    let jni = unsafe { &**env };
    let mut vm: *mut sys::JavaVM = ptr::null_mut();
    // SAFETY: `env` is valid (caller) and `vm` is a place for the pointer.
    if unsafe { (jni.v1_1.GetJavaVM)(env, &mut vm) } != JNI_OK || vm.is_null() {
        return Err(SetAssetsRefusal::NoReference);
    }
    // SAFETY: `env` and `object` are live (caller). A null answer (out of memory) is checked.
    let global = unsafe { (jni.v1_1.NewGlobalRef)(env, object) };
    if global.is_null() {
        // SAFETY: `env` is valid (caller); clearing with none pending does nothing.
        unsafe { (jni.v1_1.ExceptionClear)(env) };
        return Err(SetAssetsRefusal::NoReference);
    }
    let reference = JavaAssets { vm, global };
    // ndk-sys names the `JNIEnv` and `jobject` types from jni-sys 0.3 and jni from 0.4; both are
    // the same C pointers, so the casts are exact.
    // SAFETY: `env` is this thread's with no exception pending (caller) and `global` a live
    // global reference to an `AssetManager` (caller, just made). The platform throws a Java
    // exception before it answers null; the null answer is checked below.
    let manager = unsafe { ndk_sys::AAssetManager_fromJava(env.cast(), global.cast()) };
    let Some(manager) = NonNull::new(manager) else {
        // SAFETY: `env` is valid (caller); the exception the platform threw is cleared before
        // the next JNI call, the reference's delete.
        unsafe { (jni.v1_1.ExceptionClear)(env) };
        reference.release();
        return Err(SetAssetsRefusal::NoManager);
    };
    // SAFETY: `NdkAssets::new`'s duty: `manager` is `AAssetManager_fromJava`'s answer for the
    // object `reference` keeps alive, and the owner made here releases `reference` only after
    // its gate is closed and no read is inside (`Owner`'s drop).
    let calls = unsafe { NdkAssets::new(manager) };
    Ok(Owner::new(calls, reference))
}

/// The global reference to the Java `AssetManager`, and the `JavaVM` to find a `JNIEnv` with
/// when it is deleted. Raw JNI handles, so `!Send` and `!Sync`.
pub(super) struct JavaAssets {
    vm: *mut sys::JavaVM,
    global: sys::jobject,
}

impl Reference for JavaAssets {
    /// Deletes the global reference on the calling thread, the main thread at `nativeDestroy`.
    /// Without a `JNIEnv` on that thread the reference is kept, which only holds the object
    /// longer.
    fn release(self) {
        let mut env: *mut c_void = ptr::null_mut();
        // SAFETY: `vm` is the process's live `JavaVM` (`take_manager` read it); `env` is a
        // place for the pointer.
        let found = unsafe { ((**self.vm).v1_2.GetEnv)(self.vm, &mut env, sys::JNI_VERSION_1_6) };
        if found != JNI_OK || env.is_null() {
            return;
        }
        let env = env.cast::<sys::JNIEnv>();
        // SAFETY: `env` is this thread's; `global` is a live global reference (`take_manager`
        // made it), and taking `self` by value makes this its one delete.
        unsafe { ((**env).v1_1.DeleteGlobalRef)(env, self.global) };
    }
}
