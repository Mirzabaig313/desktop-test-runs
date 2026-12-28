//! Hands the app's Java `AssetManager` to the asset reader (`crate::assets`).
//!
//! The native manager is valid only while the Java object lives (`asset_manager_jni.h`), so
//! [`HeldAssets`] keeps a global reference to it. Its drop, on the main thread, closes the reader,
//! waits for the reads still running and deletes the reference. [`JavaAssets`] holds raw JNI
//! handles, so it is `!Send` and cannot move to a pool thread.

use std::ffi::c_void;
use std::ptr::{self, NonNull};

use jni::EnvUnowned;
use jni::objects::{JClass, JObject};
use jni::sys::{self, JNI_OK, jlong};

use super::{App, app, guarded};
use crate::assets::plan::{SetAssetsRefusal, check_set_assets};
use crate::assets::{NdkAssets, Owner, Reference};
use crate::logcat;

pub(super) type HeldAssets = Owner<NdkAssets, JavaAssets>;

/// Main thread, once, after `nativeCreate`. Installs the reader of the APK's `assets/` folder. A
/// refusal installs nothing and logs one fixed line.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeSetAssets<'caller>(
    env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    host: jlong,
    assets: JObject<'caller>,
) {
    guarded("nativeSetAssets", (), || {
        let mut held = app(host);
        // SAFETY: the env is this call's, with no exception pending as no JNI call was made yet,
        // and `assets` is this call's argument, null or a live local reference.
        let installed = unsafe { install(env.as_raw(), held.as_deref_mut(), assets.as_raw()) };
        if let Err(refusal) = installed {
            logcat::error(refusal.log_line());
        }
    });
}

/// # Safety
///
/// `env` is the calling thread's `JNIEnv` with no exception pending, and `object` is null or a live
/// reference.
unsafe fn install(
    env: *mut sys::JNIEnv,
    app: Option<&mut App>,
    object: sys::jobject,
) -> Result<(), SetAssetsRefusal> {
    check_set_assets(
        app.as_ref().map(|app| app.assets.is_some()),
        object.is_null(),
        // SAFETY: `env` is valid (caller), and `check_set_assets` calls this only for a non-null
        // `object`, which is then live.
        || unsafe { is_asset_manager(env, object) },
    )?;
    let app = app.ok_or(SetAssetsRefusal::DeadHost)?;
    // SAFETY: `env` and `object` are valid (caller), and `object` is a non-null `AssetManager`,
    // checked above.
    let owner = unsafe { take_manager(env, object) }?;
    app.host
        .core_mut()
        .app_mut()
        .set_asset_reader(Some(owner.reader()));
    app.assets = Some(owner);
    Ok(())
}

/// False, with the exception cleared, when the class is not found.
///
/// # Safety
///
/// `env` is the calling thread's `JNIEnv` with no exception pending, and `object` a live, non-null
/// reference.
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

/// Takes a global reference to `object` and makes the reader's owner over its native manager.
///
/// # Safety
///
/// `env` is the calling thread's `JNIEnv` with no exception pending, and `object` a live, non-null
/// reference to an `android.content.res.AssetManager`.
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
    // ndk-sys takes the `JNIEnv` and `jobject` types of jni-sys 0.3 and jni those of 0.4. Both are
    // the same C pointers.
    // SAFETY: `env` is this thread's with no exception pending (caller), and `global` is a live
    // reference to an `AssetManager`. A null answer is checked below.
    let manager = unsafe { ndk_sys::AAssetManager_fromJava(env.cast(), global.cast()) };
    let Some(manager) = NonNull::new(manager) else {
        // SAFETY: `env` is valid (caller). The platform throws before it answers null, and the
        // exception has to go before the next JNI call.
        unsafe { (jni.v1_1.ExceptionClear)(env) };
        reference.release();
        return Err(SetAssetsRefusal::NoManager);
    };
    // SAFETY: `manager` belongs to the object that `reference` keeps alive, and the owner releases
    // `reference` only after its gate is closed and no read is inside.
    let calls = unsafe { NdkAssets::new(manager) };
    Ok(Owner::new(calls, reference))
}

/// The global reference to the Java `AssetManager`, and the VM to delete it with.
pub(super) struct JavaAssets {
    vm: *mut sys::JavaVM,
    global: sys::jobject,
}

impl Reference for JavaAssets {
    /// Without a `JNIEnv` on this thread the reference is kept, which only holds the object longer.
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
