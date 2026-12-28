//! The `app!` macro.

/// Declares the app that the Android host runs and installs its global allocator.
///
/// Use it once, at the root of the app's `cdylib` crate. The closure returns the app's
/// [`AppConfig`](crate::AppConfig); the host calls it when the activity starts. The macro has
/// three forms, which differ in what happens to freed memory.
///
/// # Freed memory is zeroed
///
/// By default every heap block is zeroed before the system allocator gets it back, so a password
/// or a key does not stay readable in freed memory. [`ZeroOnFree`](crate::ZeroOnFree) lists what
/// this does not cover.
///
/// ```standalone_crate
/// framebind_android::app!(|| framebind_android::AppConfig::new(framebind_gallery::gallery));
/// # fn main() {
/// #     use framebind_android::{ZeroOnFree, ZeroOnFreeChoice};
/// #     let _: &ZeroOnFree = &__FRAMEBIND_ALLOCATOR;
/// #     assert_eq!(FRAMEBIND_ZERO_ON_FREE, ZeroOnFreeChoice::On);
/// #     assert_eq!(__framebind_android_app().zero_on_free(), ZeroOnFreeChoice::On);
/// # }
/// ```
///
/// # With the app's own allocator
///
/// `allocator: Type = value` names the allocator, with a constant expression that makes it. Blocks
/// are still zeroed before it frees them.
///
/// ```standalone_crate
/// # use std::alloc::{GlobalAlloc, Layout, System};
/// # use std::sync::atomic::{AtomicUsize, Ordering};
/// /// Any `GlobalAlloc`.
/// pub struct MyAlloc;
/// # static FREES: AtomicUsize = AtomicUsize::new(0);
/// # static UNZEROED_FREES: AtomicUsize = AtomicUsize::new(0);
/// # // SAFETY: every method passes its call to `System` unchanged, with the caller's layout.
/// # unsafe impl GlobalAlloc for MyAlloc {
/// #     unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
/// #         // SAFETY: the caller keeps `GlobalAlloc::alloc`'s contract.
/// #         unsafe { System.alloc(layout) }
/// #     }
/// #     unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
/// #         // SAFETY: `ptr` is a live block of `layout.size()` bytes (the caller's duty).
/// #         let bytes = unsafe { std::slice::from_raw_parts(ptr, layout.size()) };
/// #         if bytes.iter().any(|&b| b != 0) {
/// #             UNZEROED_FREES.fetch_add(1, Ordering::Relaxed);
/// #         }
/// #         FREES.fetch_add(1, Ordering::Relaxed);
/// #         // SAFETY: the caller keeps `GlobalAlloc::dealloc`'s contract.
/// #         unsafe { System.dealloc(ptr, layout) }
/// #     }
/// # }
///
/// framebind_android::app!(
///     || framebind_android::AppConfig::new(framebind_gallery::gallery),
///     allocator: MyAlloc = MyAlloc,
/// );
/// # fn main() {
/// #     use framebind_android::{ZeroOnFree, ZeroOnFreeChoice};
/// #     let _: &ZeroOnFree<MyAlloc> = &__FRAMEBIND_ALLOCATOR;
/// #     let before = FREES.load(Ordering::Relaxed);
/// #     drop(std::hint::black_box(vec![0xAB_u8; 4096]));
/// #     assert!(FREES.load(Ordering::Relaxed) > before);
/// #     assert_eq!(UNZEROED_FREES.load(Ordering::Relaxed), 0);
/// #     assert_eq!(FRAMEBIND_ZERO_ON_FREE, ZeroOnFreeChoice::On);
/// #     assert_eq!(__framebind_android_app().zero_on_free(), ZeroOnFreeChoice::On);
/// # }
/// ```
///
/// # Without zeroing
///
/// `zero_on_free = off` installs no allocator. The app runs on the system's, or on one it declares
/// with `#[global_allocator]`. Freed blocks then keep their bytes until something overwrites them,
/// and a memory dump or a bug that reads freed memory can show a secret. Only the framework's own
/// wipes of secret text remain. Use it for an allocator that wipes on free itself, or for an app
/// that holds no secrets.
///
/// ```standalone_crate
/// #[global_allocator]
/// static MY_ALLOCATOR: std::alloc::System = std::alloc::System;
///
/// framebind_android::app!(
///     || framebind_android::AppConfig::new(framebind_gallery::gallery),
///     zero_on_free = off,
/// );
/// # fn main() {
/// #     use framebind_android::ZeroOnFreeChoice;
/// #     assert_eq!(FRAMEBIND_ZERO_ON_FREE, ZeroOnFreeChoice::Off);
/// #     assert_eq!(__framebind_android_app().zero_on_free(), ZeroOnFreeChoice::Off);
/// #     __framebind_zero_on_free_off();
/// # }
/// ```
///
/// The app's `framebind-app.properties` then needs the line
/// `security.off.zero-on-free = <reason>`. The Gradle plugin refuses the library without it, and
/// refuses the line for a library that does zero. The host logs `zero_on_free=off` at start.
///
/// # Build errors
///
/// The default form beside an allocator of the app's own does not compile, as a binary has one
/// global allocator. Use one of the other two forms.
///
/// ```compile_fail
/// #[global_allocator]
/// static MY_ALLOCATOR: std::alloc::System = std::alloc::System;
///
/// framebind_android::app!(|| framebind_android::AppConfig::new(framebind_gallery::gallery));
/// # fn main() {}
/// ```
///
/// A second `app!` line in the crate does not compile either.
///
/// A crate that links the host but has no `app!` line still links on Android, and then fails at
/// `System.loadLibrary` with an `UnsatisfiedLinkError`. These lines in the `main` of the crate's
/// `build.rs` make that a link error:
///
/// ```
/// if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
///     println!("cargo:rustc-link-arg-cdylib=-Wl,--no-undefined");
/// }
/// ```
///
/// # What it defines
///
/// - `__framebind_android_app`, the exported function the host calls for the config;
/// - `FRAMEBIND_ZERO_ON_FREE`, a public [`ZeroOnFreeChoice`](crate::ZeroOnFreeChoice) constant in
///   the module of the `app!` line;
/// - in the first two forms the `#[global_allocator]` static.
#[macro_export]
macro_rules! app {
    (@config $config:expr, $choice:expr) => {
        /// The allocator choice of this crate's `framebind_android::app!` line.
        pub const FRAMEBIND_ZERO_ON_FREE: $crate::ZeroOnFreeChoice = $choice;

        /// The app's config, for the host.
        // SAFETY: the host declares this function with the same signature and calls it from
        // `nativeCreate`. A second definition in the app's crate does not compile; one in another
        // crate or library is left to the linker.
        #[unsafe(no_mangle)]
        pub extern "Rust" fn __framebind_android_app() -> $crate::AppConfig {
            ($config)().__declared_by_app(FRAMEBIND_ZERO_ON_FREE)
        }
    };
    ($config:expr $(,)?) => {
        $crate::app!($config, allocator: ::std::alloc::System = ::std::alloc::System);
    };
    ($config:expr, allocator: $inner:ty = $value:expr $(,)?) => {
        // Emitted here because only the app's crate, not a library, may choose the process's
        // allocator.
        #[global_allocator]
        static __FRAMEBIND_ALLOCATOR: $crate::ZeroOnFree<$inner> = $crate::ZeroOnFree::new($value);
        $crate::app!(@config $config, $crate::ZeroOnFreeChoice::On);
    };
    ($config:expr, zero_on_free = off $(,)?) => {
        /// Marks this library for the Gradle plugin's check. Nothing calls it.
        // SAFETY: an exported name can clash with another symbol. `__framebind_` names are the
        // framework's own, and a second definition in one crate does not compile.
        #[unsafe(no_mangle)]
        pub extern "C" fn __framebind_zero_on_free_off() {}
        $crate::app!(@config $config, $crate::ZeroOnFreeChoice::Off);
    };
    ($($other:tt)*) => {
        ::core::compile_error!(
            "framebind_android::app! takes `app!(config)` (freed memory zeroed), \
             `app!(config, allocator: Type = value)` (the app's allocator, freed memory zeroed) \
             or `app!(config, zero_on_free = off)` (freed memory not zeroed)"
        );
    };
}

/// Compile-time checks of [`app!`](crate::app) that its own docs do not need.
///
/// Only the opt-out exports the marker function:
///
/// ```compile_fail
/// framebind_android::app!(|| framebind_android::AppConfig::new(framebind_gallery::gallery));
/// # fn main() {
/// #     __framebind_zero_on_free_off();
/// # }
/// ```
///
/// ```compile_fail
/// framebind_android::app!(
///     || framebind_android::AppConfig::new(framebind_gallery::gallery),
///     allocator: std::alloc::System = std::alloc::System,
/// );
/// # fn main() {
/// #     __framebind_zero_on_free_off();
/// # }
/// ```
///
/// An unknown option is refused:
///
/// ```compile_fail
/// framebind_android::app!(
///     || framebind_android::AppConfig::new(framebind_gallery::gallery),
///     own_allocator,
/// );
/// # fn main() {}
/// ```
#[cfg(doctest)]
struct AppMacroChecks;
