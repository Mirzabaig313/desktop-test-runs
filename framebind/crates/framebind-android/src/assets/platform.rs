//! [`NdkAssets`]: the read's calls into the NDK's asset manager (`asset_manager.h`), from
//! `libandroid`, which every Android build links. The only `unsafe` of the read is here.

use std::ffi::{CStr, c_int, c_void};
use std::ptr::NonNull;

use super::AssetCalls;

// `AASSET_MODE_STREAMING`, as the images spec (§12.2) asks: `BUFFER` mode may inflate a compressed
// asset whole into an unwiped platform buffer before the length check (unchecked in the platform
// source).
const _: () = assert!(ndk_sys::AASSET_MODE_STREAMING == 2);

/// The calls over one native asset manager. It holds only the pointer; what keeps the manager
/// valid is the Java `AssetManager`'s global reference, which the host's `Owner` lets go only
/// after the reader is closed and no read is inside these calls (`super::Gate`).
pub(crate) struct NdkAssets {
    manager: NonNull<ndk_sys::AAssetManager>,
}

impl NdkAssets {
    /// The calls over `manager`.
    ///
    /// # Safety
    ///
    /// `manager` is `AAssetManager_fromJava`'s answer for a Java `AssetManager` that stays
    /// alive (a global reference) for as long as these calls run: `super::Owner` releases the
    /// reference only after its gate is closed and no read is inside.
    pub(crate) unsafe fn new(manager: NonNull<ndk_sys::AAssetManager>) -> NdkAssets {
        NdkAssets { manager }
    }
}

// SAFETY: the native manager "may be shared across multiple threads" (`asset_manager.h:56`);
// the value is only its pointer, and every `AAsset` it opens stays on the thread that opened it
// (`Asset` is `!Send`).
unsafe impl Send for NdkAssets {}
// SAFETY: the native manager "may be shared across multiple threads" (`asset_manager.h:56`),
// and the value is only its pointer, which never changes.
unsafe impl Sync for NdkAssets {}

/// A live, open `AAsset`. Only [`NdkAssets::open`] makes one and only [`NdkAssets::close`],
/// which takes it by value, ends it, so while one exists its pointer is live. The pointer makes
/// it `!Send` and `!Sync`: an `AAsset` is not thread-safe (`asset_manager.h:74-75`).
pub(crate) struct Asset(NonNull<ndk_sys::AAsset>);

impl AssetCalls for NdkAssets {
    type Asset = Asset;

    fn open(&self, name: &CStr) -> Option<Asset> {
        let mode = ndk_sys::AASSET_MODE_STREAMING as c_int;
        // SAFETY: the manager is live (`NdkAssets::new`'s duty); `name` is a NUL-terminated
        // string that lives through the call; a null answer is checked below.
        let asset =
            unsafe { ndk_sys::AAssetManager_open(self.manager.as_ptr(), name.as_ptr(), mode) };
        NonNull::new(asset).map(Asset)
    }

    fn length(&self, asset: &Asset) -> i64 {
        // SAFETY: the asset is open (`Asset`), on this thread, which opened it.
        unsafe { ndk_sys::AAsset_getLength64(asset.0.as_ptr()) }
    }

    fn read(&self, asset: &mut Asset, into: &mut [u8]) -> i32 {
        // SAFETY: the asset is open (`Asset`) on this thread and borrowed mutably for the call;
        // the pointer and the count are one slice's, borrowed mutably, and the platform writes
        // at most `count` bytes (`asset_manager.h`, `AAsset_read`).
        unsafe {
            ndk_sys::AAsset_read(
                asset.0.as_ptr(),
                into.as_mut_ptr().cast::<c_void>(),
                into.len(),
            )
        }
    }

    fn close(&self, asset: Asset) {
        // SAFETY: the asset is open (`Asset`) on this thread, and taking it by value makes this
        // its last use.
        unsafe { ndk_sys::AAsset_close(asset.0.as_ptr()) };
    }
}
