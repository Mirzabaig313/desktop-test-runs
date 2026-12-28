//! [`NdkAssets`]: the read's calls into the NDK's asset manager.

use std::ffi::{CStr, c_int, c_void};
use std::ptr::NonNull;

use super::AssetCalls;

// `AASSET_MODE_BUFFER` may inflate a compressed asset whole into a platform buffer that is not
// wiped, before its length is checked. Not checked in the platform's source.
const _: () = assert!(ndk_sys::AASSET_MODE_STREAMING == 2);

/// The calls over one native asset manager. The Java `AssetManager`'s global reference keeps it
/// valid, which `super::Owner` releases only after the last read.
pub(crate) struct NdkAssets {
    manager: NonNull<ndk_sys::AAssetManager>,
}

impl NdkAssets {
    /// # Safety
    ///
    /// `manager` is `AAssetManager_fromJava`'s answer for a Java `AssetManager` that stays alive
    /// for as long as these calls run.
    pub(crate) unsafe fn new(manager: NonNull<ndk_sys::AAssetManager>) -> NdkAssets {
        NdkAssets { manager }
    }
}

// SAFETY: the native manager "may be shared across multiple threads" (`asset_manager.h`), and every
// `AAsset` stays on the thread that opened it (`Asset` is `!Send`).
unsafe impl Send for NdkAssets {}
// SAFETY: as for `Send`, and the pointer never changes.
unsafe impl Sync for NdkAssets {}

/// A live, open `AAsset`: only [`NdkAssets::close`], which takes it by value, ends it. The pointer
/// makes it `!Send`, as an `AAsset` is not thread-safe (`asset_manager.h`).
pub(crate) struct Asset(NonNull<ndk_sys::AAsset>);

impl AssetCalls for NdkAssets {
    type Asset = Asset;

    fn open(&self, name: &CStr) -> Option<Asset> {
        let mode = ndk_sys::AASSET_MODE_STREAMING as c_int;
        // SAFETY: the manager is live (`NdkAssets::new`), and `name` is NUL-terminated and lives
        // through the call.
        let asset =
            unsafe { ndk_sys::AAssetManager_open(self.manager.as_ptr(), name.as_ptr(), mode) };
        NonNull::new(asset).map(Asset)
    }

    fn length(&self, asset: &Asset) -> i64 {
        // SAFETY: the asset is open (`Asset`), on this thread, which opened it.
        unsafe { ndk_sys::AAsset_getLength64(asset.0.as_ptr()) }
    }

    fn read(&self, asset: &mut Asset, into: &mut [u8]) -> i32 {
        // SAFETY: the asset is open (`Asset`) on this thread and borrowed mutably. The pointer and
        // the count are one mutably borrowed slice's, and the platform writes at most `count`
        // bytes.
        unsafe {
            ndk_sys::AAsset_read(
                asset.0.as_ptr(),
                into.as_mut_ptr().cast::<c_void>(),
                into.len(),
            )
        }
    }

    fn close(&self, asset: Asset) {
        // SAFETY: the asset is open (`Asset`) on this thread, and taking it by value makes this its
        // last use.
        unsafe { ndk_sys::AAsset_close(asset.0.as_ptr()) };
    }
}
