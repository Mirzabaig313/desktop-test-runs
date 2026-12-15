//! The `app!` macro: declares the app the Android host runs and installs its allocator.

/// Declares the app the host runs, and by default installs [`ZeroOnFree`](crate::ZeroOnFree)
/// as its global allocator. Use it once, at the root of the app's `cdylib` crate (its constant lands in the module where the line is written). It has three
/// forms.
///
/// **Default: freed memory is zeroed.** `app!` installs `ZeroOnFree::system()`, so every block
/// Rust frees through the global allocator is zeroed before the system allocator gets it back
/// (what that does not cover is listed on [`ZeroOnFree`](crate::ZeroOnFree)):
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
/// **The app's own allocator, still zeroed.** `allocator: Type = value` names an allocator
/// (its type and a constant expression that makes it), and `app!` installs
/// `ZeroOnFree::new(value)` over it: blocks are allocated and freed by that allocator, and
/// zeroed before each free.
///
/// ```standalone_crate
/// # use std::alloc::{GlobalAlloc, Layout, System};
/// # use std::sync::atomic::{AtomicUsize, Ordering};
/// /// The app's allocator. This one checks, for the example, that every block it frees is zero.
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
/// **Opt-out: freed memory is not zeroed.** `zero_on_free = off` installs no allocator. The
/// app then runs on the system allocator, or on one it declares itself with
/// `#[global_allocator]`. What the app gives up: every heap block keeps its bytes after it is
/// freed, until something else writes over them, so a password, a key or a decrypted note that
/// passed through any heap buffer (a shaper's buffer, the old storage of a `String` that grew,
/// a panic's message) can still be read from the process's memory afterwards, by a memory dump
/// or a bug that reads freed memory. Only the framework's explicit wipes remain (secret text
/// buffers, sensitive layouts, staging bytes). Use it only for an allocator that wipes on free
/// itself, or for an app that holds no secret.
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
/// The opt-out also exports the marker function `__framebind_zero_on_free_off`. The Gradle
/// plugin's `CheckNativeLibraryTask` refuses a library that exports it unless
/// `framebind-app.properties` carries `security.off.zero-on-free = <reason>`, and refuses that
/// key in a library without the marker, so the opt-out is written down where a reviewer reads
/// the app's settings. The other two forms export no marker:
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
/// The opt-out is not silent at run time: every form emits `FRAMEBIND_ZERO_ON_FREE`, a public
/// [`ZeroOnFreeChoice`](crate::ZeroOnFreeChoice) constant in the module where the `app!` line is written, and records
/// the same value in the config, where [`AppConfig::zero_on_free`](crate::AppConfig::zero_on_free) reads it; the Android host
/// writes `zero_on_free=off` to the log at start for the opt-out. The build prints nothing
/// about it.
///
/// The default form beside an allocator of the app's own fails to build, with rustc's error
/// that a binary cannot define more than one global allocator; the app then picks
/// `allocator: Type = value` (to keep the zeroing) or `zero_on_free = off`:
///
/// ```compile_fail
/// #[global_allocator]
/// static MY_ALLOCATOR: std::alloc::System = std::alloc::System;
///
/// framebind_android::app!(|| framebind_android::AppConfig::new(framebind_gallery::gallery));
/// # fn main() {}
/// ```
///
/// Any other option fails to build with a message that lists the three forms; a bare word such
/// as `own_allocator` is refused, so turning the zeroing off always reads `zero_on_free = off`:
///
/// ```compile_fail
/// framebind_android::app!(
///     || framebind_android::AppConfig::new(framebind_gallery::gallery),
///     own_allocator,
/// );
/// # fn main() {}
/// ```
///
/// What it expands to: the exported function `__framebind_android_app`, which the host calls
/// when it starts (in `nativeCreate`) to get the app's [`AppConfig`](crate::AppConfig); the
/// constant `FRAMEBIND_ZERO_ON_FREE`; and, in the first two forms, the
/// `#[global_allocator]` static `__FRAMEBIND_ALLOCATOR`. Exporting the function takes
/// `#[unsafe(no_mangle)]`: that attribute is the only `unsafe` an app crate carries, and it
/// comes from this macro, so the app's author writes none by hand. The allocator's own
/// `unsafe impl` lives in `framebind-android`.
///
/// The host's library names the function and the app crate's `app!` defines it. Rust links
/// Android `cdylib`s without `--no-undefined`, so on its own a crate that links the host but
/// has no `app!` still links, and then fails at `System.loadLibrary` with
/// `UnsatisfiedLinkError` (cannot locate `__framebind_android_app`) before any native call. To
/// make that a link error, every app crate carries a `build.rs` whose `main` is these three
/// lines (as `crates/framebind-gallery-android/build.rs`):
///
/// ```
/// if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
///     println!("cargo:rustc-link-arg-cdylib=-Wl,--no-undefined");
/// }
/// ```
///
/// A crate that does not name the host at all (no `app!` and no other use of it) links none of
/// it, so its library exports no JNI entry points and `--no-undefined` has nothing to catch.
/// The Gradle plugin refuses such a library: its `CheckNativeLibraryTask` checks that the
/// app's library exports `Java_dev_framebind_host_RustBridge_nativeCreate`. On a phone,
/// either failure
/// (a library that does not load, or one without the entry points) shows `HostActivity`'s
/// start-up error message instead of crashing.
///
/// Two `app!` lines in one crate fail to build, in debug and release builds alike: in one
/// module the function, the constant and the static are defined twice; in two modules rustc
/// refuses the second exported function ("symbol `__framebind_android_app` is already
/// defined"). Two default or allocator forms anywhere in one binary also fail as two global
/// allocators. Two opt-out lines in two separate crates linked into one library define the
/// exported function twice, which is left to the linker.
#[macro_export]
macro_rules! app {
    (@config $config:expr, $choice:expr) => {
        /// Which allocator this crate's `framebind_android::app!` line installed. It reports
        /// what the line wrote, not which allocator the process runs.
        pub const FRAMEBIND_ZERO_ON_FREE: $crate::ZeroOnFreeChoice = $choice;

        /// The app's config, for the host (see `framebind_android::app!`).
        // SAFETY: `no_mangle` exports this function for the host's `extern "Rust"` declaration
        // in `nativeCreate` (`framebind-android/src/lib.rs`), which calls it with that
        // declaration's signature: the two signatures stay identical. The framework emits the
        // name only here; an app that writes the definition by hand takes on the same
        // signature (see `nativeCreate`). A second definition in the app's crate fails to
        // build; that rule does not cover a symbol of the same name in another crate or
        // library linked into the app, which is left to the linker.
        #[unsafe(no_mangle)]
        pub extern "Rust" fn __framebind_android_app() -> $crate::AppConfig {
            ($config)().__declared_by_app(FRAMEBIND_ZERO_ON_FREE)
        }
    };
    ($config:expr $(,)?) => {
        // The default is the `allocator:` form over the system allocator, so one expansion,
        // which the `allocator:` doctest checks, installs every `ZeroOnFree`.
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
        // No allocator: the app opted out of zeroing on free. The marker function tells the
        // Gradle plugin's `CheckNativeLibraryTask`, which refuses the library unless the app's
        // `framebind-app.properties` carries `security.off.zero-on-free`.
        /// Marks this library as built with `zero_on_free = off`, for the Gradle plugin's check.
        /// It does nothing; nothing calls it.
        // SAFETY: `no_mangle` is unsafe only because an exported name can clash with another symbol of
        // the same name. This one is in the framework's reserved `__framebind_` names, emitted
        // only by this arm, and a second definition in one crate fails to build.
        #[unsafe(no_mangle)]
        pub extern "C" fn __framebind_zero_on_free_off() {}
        $crate::app!(@config $config, $crate::ZeroOnFreeChoice::Off);
    };
    // No test checks this message: a `compile_fail` doctest cannot pin it, and without this
    // arm rustc still refuses the line ("no rules expected ...").
    ($($other:tt)*) => {
        ::core::compile_error!(
            "framebind_android::app! takes `app!(config)` (freed memory zeroed), \
             `app!(config, allocator: Type = value)` (the app's allocator, freed memory zeroed) \
             or `app!(config, zero_on_free = off)` (freed memory not zeroed)"
        );
    };
}
