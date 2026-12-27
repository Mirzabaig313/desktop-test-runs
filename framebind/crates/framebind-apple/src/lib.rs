//! The Apple host's Rust half: the C functions the Swift shell calls, over `framebind-host`, on the
//! iPhone and the Mac. An app's `staticlib` links this crate and declares its root view with
//! [`app!`]; the C functions (`framebind_host_*`, declared in `framebind_host.h`) are exported
//! from that archive. A Mac Catalyst build of the UIKit shell is the check of the iPhone's shell on
//! a Mac, and is not shipped.
//!
//! The shell runs on the main thread and every function runs on it. The UI thread owns the app;
//! the render thread (`framebind_host::render_thread`) owns the Metal backend.
//!
//! Everything the shell passes is checked here before it reaches the app: handles, sizes, scales,
//! font entries and the log callback. A handle is a number from `framebind_host::handles`, never
//! an address, and 0 is "no host".
//!
//! Off Apple targets only the constants, the codes and the macro are built.
//!
//! # What is promised
//!
//! What an app names follows the [version promise](framebind_core#what-is-promised): [`app!`],
//! [`AppConfig`], [`CaptureHiding`], [`ZeroOnFree`], [`ZeroOnFreeChoice`], [`RendererConfig`],
//! [`RendererStage`], [`StageChoice`] and [`BackendPreference`]. The C functions, the [`codes`], [`ABI_VERSION`] and the
//! limits are between Framebind's Swift shell and this crate, and may change in any release.
//!
//! # Unsafe code
//!
//! Outside tests, `unsafe` in this crate is in `ffi` (the exports that read the shell's pointers,
//! the handle table's addresses, `pthread_main_np` and the `extern "Rust"` call of the app's
//! config), `fonts` (the font entry array and the byte ranges it points to), `host` (the layer
//! pointer handed to the backend, and the view pointer whose class is asked), `image_decoder` (the
//! ImageIO, Core Graphics and Core Foundation calls its `bindings.rs` declares), `assets` (the
//! three Core Foundation calls that find the bundle's resources folder),
//! `lab::usage` (`getrusage` and `task_info` about this process),
//! `accessibility::lookup` (an element's weak reference taken out once), and the element classes
//! with the system's constants and functions: `accessibility::uikit` on iOS targets and
//! `accessibility::appkit` on the native Mac. The page lock's kernel calls are `framebind_host`'s.
//! The log callback, the wake hook and the accessibility hook are safe function pointers, and
//! their duties are on `framebind_host_create`, `framebind_host_set_wake` and
//! `framebind_host_accessibility_attach`.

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
/// [outside the version promise](framebind_host#what-is-promised), and part of a build with the crate's
/// `lab` feature only.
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

/// The version of the C functions. `FRAMEBIND_HOST_ABI_VERSION` in `framebind_host.h` is the same
/// number, and the shell compares it with `framebind_host_abi_version()` before it calls
/// anything else.
pub const ABI_VERSION: u32 = 1;

/// The bounds of a layer's side (the largest texture Metal makes here) and of the display scale,
/// which `framebind_host_attach_layer`, `framebind_host_resize` and `framebind_host_config`
/// check. They are `framebind-host`'s, shared with the desktop hosts' viewport step, and
/// `framebind_host.h` names them `FRAMEBIND_MAX_SURFACE_SIDE_PX`, `FRAMEBIND_MIN_DISPLAY_SCALE`
/// and `FRAMEBIND_MAX_DISPLAY_SCALE`.
pub use framebind_host::host::viewport::{
    MAX_DISPLAY_SCALE, MAX_SURFACE_SIDE_PX, MIN_DISPLAY_SCALE,
};

/// The most font entries `framebind_host_create` takes (`n`); more is refused with no host. The
/// shell sends the primary font, the files of CoreText's cascade list (about 30) and eight probes.
pub const MAX_FONT_ENTRIES: usize = 64;

/// The largest font file the host maps, in bytes: 256 MiB. Apple Color Emoji is 192 MB and is one
/// file of the chain; Android's `MAX_FONT_BYTES` stays 64 MiB. A file over this is missing: its
/// slot never draws. Address space only, since a mapping costs the pages read.
pub const MAX_MAPPED_FONT_BYTES: u64 = 256 << 20;

/// Declares the app the host runs, and by default installs [`ZeroOnFree`] as its global
/// allocator. Use it once, at the root of the app's `staticlib` crate. It has three forms, the
/// same as `framebind_android::app!`.
///
/// **Default: freed memory is zeroed.** `app!` installs `ZeroOnFree::system()`, so every block
/// Rust frees through the global allocator is zeroed before the system allocator gets it back
/// (what that does not cover is listed on [`ZeroOnFree`]):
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
/// **The app's own allocator, still zeroed.** `allocator: Type = value` names an allocator (its
/// type and a constant expression that makes it), and `app!` installs `ZeroOnFree::new(value)`
/// over it.
///
/// **Opt-out: freed memory is not zeroed.** `zero_on_free = off` installs no allocator. The app
/// then runs on the system allocator, or on one it declares itself with `#[global_allocator]`.
/// What the app gives up: every heap block keeps its bytes after it is freed, until something
/// else writes over them, so a password or a key that passed through any heap buffer can still
/// be read from the process's memory by a memory dump or a bug that reads freed memory. The host
/// logs `zero_on_free=off` at start for the opt-out. The form also exports the marker function
/// `__framebind_zero_on_free_off`, which nothing calls:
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
/// The default form beside an allocator of the app's own fails to build, with rustc's error
/// that a binary cannot define more than one global allocator:
///
/// ```compile_fail
/// #[global_allocator]
/// static MY_ALLOCATOR: std::alloc::System = std::alloc::System;
///
/// framebind_apple::app!(|| framebind_apple::AppConfig::new(framebind_gallery::gallery));
/// # fn main() {}
/// ```
///
/// What it expands to: the exported function `__framebind_apple_app`, which `framebind_host_create`
/// calls to get the app's [`AppConfig`]; the constant `FRAMEBIND_ZERO_ON_FREE`; and, in the first
/// two forms, the `#[global_allocator]` static `__FRAMEBIND_ALLOCATOR`. Exporting the function
/// takes `#[unsafe(no_mangle)]`: that attribute is the only `unsafe` an app crate carries, and it
/// comes from this macro.
///
/// The host's archive names the function and the app crate's `app!` defines it. A static
/// library links in the app's own linker step, so a crate with no `app!` fails there with an
/// undefined `__framebind_apple_app`, and no build script is needed.
#[macro_export]
macro_rules! app {
    (@config $config:expr, $choice:expr) => {
        /// Which allocator this crate's `framebind_apple::app!` line installed. It reports what
        /// the line wrote, not which allocator the process runs.
        pub const FRAMEBIND_ZERO_ON_FREE: $crate::ZeroOnFreeChoice = $choice;

        /// The app's config, for the host (see `framebind_apple::app!`).
        // SAFETY: `no_mangle` exports this function for the host's `extern "Rust"` declaration
        // in `framebind_host_create` (`framebind-apple/src/ffi/mod.rs`), which calls it with that
        // declaration's signature: the two signatures stay identical. The framework emits the
        // name only here; an app that writes the definition by hand takes on the same
        // signature. A second definition in the app's crate fails to build; a symbol of the
        // same name in another crate linked into the app is left to the linker.
        #[unsafe(no_mangle)]
        pub extern "Rust" fn __framebind_apple_app() -> $crate::AppConfig {
            ($config)().__declared_by_app(FRAMEBIND_ZERO_ON_FREE)
        }
    };
    ($config:expr $(,)?) => {
        // The default is the `allocator:` form over the system allocator, so one expansion
        // installs every `ZeroOnFree`.
        $crate::app!($config, allocator: ::std::alloc::System = ::std::alloc::System);
    };
    ($config:expr, allocator: $inner:ty = $value:expr $(,)?) => {
        // The app's allocator (or the system's) under `ZeroOnFree`: it allocates and frees
        // every block, and `ZeroOnFree` zeroes each block before passing its free on. A library
        // must not choose the process's allocator, so the static is emitted here, in the app's
        // own crate, which is the binary; a second global allocator in it is a build error.
        #[global_allocator]
        static __FRAMEBIND_ALLOCATOR: $crate::ZeroOnFree<$inner> = $crate::ZeroOnFree::new($value);
        $crate::app!(@config $config, $crate::ZeroOnFreeChoice::On);
    };
    ($config:expr, zero_on_free = off $(,)?) => {
        // No allocator: the app opted out of zeroing on free.
        /// Marks this library as built with `zero_on_free = off`. It does nothing; nothing calls
        /// it.
        // SAFETY: `no_mangle` is unsafe only because an exported name can clash with another
        // symbol of the same name. This one is in the framework's reserved `__framebind_` names,
        // emitted only by this arm, and a second definition in one crate fails to build.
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
