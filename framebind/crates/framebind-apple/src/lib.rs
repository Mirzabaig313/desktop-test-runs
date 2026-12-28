//! The Apple host: the C functions (`framebind_host_*`, declared in `framebind_host.h`) that the
//! Swift shell calls on the iPhone and the Mac. An app's `staticlib` links this crate and declares
//! its root view with [`app!`].
//!
//! Every function but `framebind_host_abi_version` runs on the main thread. A host is named by a
//! number, never an address, and 0 is no host.
//!
//! Off Apple targets only the constants, the codes and the macro are built.
//!
//! # What is promised
//!
//! What an app names follows the [version promise](framebind_core#what-is-promised): [`app!`],
//! [`AppConfig`], [`CaptureHiding`], [`ZeroOnFree`], [`ZeroOnFreeChoice`], [`RendererConfig`],
//! [`RendererStage`], [`StageChoice`] and [`BackendPreference`]. The C functions, the [`codes`],
//! [`ABI_VERSION`] and the limits are between Framebind's Swift shell and this crate, and may
//! change in any release.

pub mod codes;

#[cfg(target_vendor = "apple")]
mod accessibility;
#[cfg(target_vendor = "apple")]
mod assets;
#[cfg(target_vendor = "apple")]
mod back;
#[cfg(any(test, target_vendor = "apple"))]
mod content_type;
#[cfg(any(test, target_vendor = "apple"))]
mod cover;
#[cfg(target_vendor = "apple")]
mod ffi;
#[cfg(target_vendor = "apple")]
mod fonts;
#[cfg(all(fuzzing, target_os = "macos"))]
pub mod fuzz_entry;
#[cfg(target_vendor = "apple")]
mod host;
#[cfg(target_vendor = "apple")]
mod image_decoder;
#[cfg(target_vendor = "apple")]
mod ime;
#[cfg(target_vendor = "apple")]
mod keyboard;
#[cfg(target_vendor = "apple")]
mod keys;
#[cfg(all(target_vendor = "apple", any(test, feature = "lab")))]
mod lab;
#[cfg(target_vendor = "apple")]
mod log;
#[cfg(target_vendor = "apple")]
mod menu;
#[cfg(target_vendor = "apple")]
mod page_lock;
#[cfg(target_vendor = "apple")]
mod scroll;
#[cfg(all(test, target_vendor = "apple"))]
mod test_support;
#[cfg(target_vendor = "apple")]
mod touch;

/// The screens Framebind's own lab opens an app on,
/// [outside the version promise](framebind_host#what-is-promised). Only with the feature `lab`.
#[cfg(feature = "lab")]
pub use framebind_host::LabScreen;
/// An app names all of these through this crate alone:
///
/// ```
/// use framebind_apple::{AppConfig, CaptureHiding};
///
/// fn config() -> AppConfig {
///     AppConfig::new(framebind_gallery::gallery).hide_in_capture(CaptureHiding::App)
/// }
/// # let _ = config();
/// ```
pub use framebind_host::{AppConfig, CaptureHiding, ZeroOnFree, ZeroOnFreeChoice};
pub use framebind_render::renderer_config::{
    BackendPreference, RendererConfig, RendererStage, StageChoice,
};

/// The version of the C functions, `FRAMEBIND_HOST_ABI_VERSION` in `framebind_host.h`. The shell
/// compares it with `framebind_host_abi_version()` before it calls anything else.
pub const ABI_VERSION: u32 = 1;

/// The largest side of a layer in physical px, and the range of the display scale.
/// `framebind_host_attach_layer`, `framebind_host_resize` and `framebind_host_config` refuse values
/// outside them.
pub use framebind_host::host::viewport::{
    MAX_DISPLAY_SCALE, MAX_SURFACE_SIDE_PX, MIN_DISPLAY_SCALE,
};

/// Most font entries `framebind_host_create` takes. With more it starts no host.
pub const MAX_FONT_ENTRIES: usize = 64;

/// Largest font file the host maps, in bytes. Apple Color Emoji alone is 192 MB. A larger file
/// counts as missing.
pub const MAX_MAPPED_FONT_BYTES: u64 = 256 << 20;

/// Declares the app the host runs, and by default installs [`ZeroOnFree`] as its global allocator.
/// Use it once, at the root of the app's `staticlib` crate. Its three forms are those of
/// `framebind_android::app!`.
///
/// # Freed memory is zeroed
///
/// The default. Every block Rust frees through the global allocator is zeroed before the system
/// allocator gets it back. [`ZeroOnFree`] lists what this does not cover.
///
/// ```standalone_crate
/// framebind_apple::app!(|| framebind_apple::AppConfig::new(framebind_gallery::gallery));
/// # fn main() {
/// #     use framebind_apple::{ZeroOnFree, ZeroOnFreeChoice};
/// #     let _: &ZeroOnFree = &__FRAMEBIND_ALLOCATOR;
/// #     assert_eq!(FRAMEBIND_ZERO_ON_FREE, ZeroOnFreeChoice::On);
/// #     assert_eq!(__framebind_apple_app().zero_on_free(), ZeroOnFreeChoice::On);
/// # }
/// ```
///
/// # With the app's own allocator
///
/// `allocator: Type = value` zeroes freed memory over an allocator of the app's own. The value is a
/// constant expression.
///
/// # Freed memory is not zeroed
///
/// `zero_on_free = off` installs no allocator, so the app may declare one with
/// `#[global_allocator]`. A freed block then keeps its bytes until something writes over them: a
/// password or key that passed through the heap can be read from a memory dump, or by a bug that
/// reads freed memory. The host logs `zero_on_free=off` at start.
///
/// ```standalone_crate
/// #[global_allocator]
/// static MY_ALLOCATOR: std::alloc::System = std::alloc::System;
///
/// framebind_apple::app!(
///     || framebind_apple::AppConfig::new(framebind_gallery::gallery),
///     zero_on_free = off,
/// );
/// # fn main() {
/// #     use framebind_apple::ZeroOnFreeChoice;
/// #     assert_eq!(FRAMEBIND_ZERO_ON_FREE, ZeroOnFreeChoice::Off);
/// #     assert_eq!(__framebind_apple_app().zero_on_free(), ZeroOnFreeChoice::Off);
/// #     __framebind_zero_on_free_off();
/// # }
/// ```
///
/// The default form does not build beside another global allocator:
///
/// ```compile_fail
/// #[global_allocator]
/// static MY_ALLOCATOR: std::alloc::System = std::alloc::System;
///
/// framebind_apple::app!(|| framebind_apple::AppConfig::new(framebind_gallery::gallery));
/// # fn main() {}
/// ```
///
/// # Expansion
///
/// The macro exports `__framebind_apple_app`, which `framebind_host_create` calls for the
/// [`AppConfig`]. An app without an `app!` line fails to link with that symbol undefined. The macro
/// also defines the constant `FRAMEBIND_ZERO_ON_FREE`, and the static `__FRAMEBIND_ALLOCATOR` or,
/// with `zero_on_free = off`, the marker function `__framebind_zero_on_free_off`.
#[macro_export]
macro_rules! app {
    (@config $config:expr, $choice:expr) => {
        /// Whether this crate's `framebind_apple::app!` line zeroes freed memory.
        pub const FRAMEBIND_ZERO_ON_FREE: $crate::ZeroOnFreeChoice = $choice;

        /// The app's config. The host calls it at start.
        // SAFETY: the host declares this symbol in `framebind-apple/src/ffi/mod.rs` with the same
        // signature. The `__framebind_` names are the framework's, so nothing else defines it.
        #[unsafe(no_mangle)]
        pub extern "Rust" fn __framebind_apple_app() -> $crate::AppConfig {
            ($config)().__declared_by_app(FRAMEBIND_ZERO_ON_FREE)
        }
    };
    ($config:expr $(,)?) => {
        $crate::app!($config, allocator: ::std::alloc::System = ::std::alloc::System);
    };
    ($config:expr, allocator: $inner:ty = $value:expr $(,)?) => {
        // In the app's crate and not in the library: the binary chooses the process's allocator.
        #[global_allocator]
        static __FRAMEBIND_ALLOCATOR: $crate::ZeroOnFree<$inner> = $crate::ZeroOnFree::new($value);
        $crate::app!(@config $config, $crate::ZeroOnFreeChoice::On);
    };
    ($config:expr, zero_on_free = off $(,)?) => {
        /// Marks a library built with `zero_on_free = off`. Nothing calls it.
        // SAFETY: the `__framebind_` names are the framework's, so no other symbol has this one.
        #[unsafe(no_mangle)]
        pub extern "C" fn __framebind_zero_on_free_off() {}
        $crate::app!(@config $config, $crate::ZeroOnFreeChoice::Off);
    };
    ($($other:tt)*) => {
        ::core::compile_error!(
            "framebind_apple::app! takes `app!(config)` (freed memory zeroed), \
             `app!(config, allocator: Type = value)` (the app's allocator, freed memory zeroed) \
             or `app!(config, zero_on_free = off)` (freed memory not zeroed)"
        );
    };
}
