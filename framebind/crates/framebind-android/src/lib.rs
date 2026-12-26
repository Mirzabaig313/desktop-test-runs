//! Android host for the UI framework: JNI entry points for `dev.framebind.host.RustBridge`
//! and Android's wrapper of the UI-thread host (which runs the app's root view). The platform-free
//! core of that host and the render thread are in `framebind-host`.
//!
//! This is a library. An app is a `cdylib` crate that links it and declares its root view with
//! [`app!`]; the JNI entry points here are exported from that library, whose name the app's
//! `HostActivity` loads.
//!
//! Every entry point catches panics, so no unwind crosses JNI. Each runs on the Android UI
//! thread, except the plugin channel's: `nativePluginWait` runs on Kotlin's one pump thread, and
//! `nativePluginReply` and `nativePluginEvent` on any thread. Those, and `nativePluginClose`
//! (on the UI thread, from the activity's destroy path), never reach the host (UI-thread
//! state): they work on the plugin queue (`framebind_host::plugin_native::QueueNative`) through its own
//! handle.
//!
//! The accessibility exports hand AccessKit's Android adapter (`accessibility`), which speaks jni 0.21,
//! this call's env and objects; they are re-wrapped for it in this file and never outlive the
//! call. Outside tests, `unsafe` in this crate is in the JNI exports (`jni_exports`, its `fling.rs`,
//! `keyboard.rs` and its `choreographer` folder, which calls the NDK's choreographer, whose functions it finds
//! with `dlsym`, and `assets.rs`, the Java `AssetManager`'s reference and native manager),
//! `logcat.rs` (liblog), `boot_time/mod.rs` (`clock_gettime`),
//! `image_decoder/platform.rs` (the NDK's `AImageDecoder`), `assets/platform.rs` (the NDK's
//! `AAssetManager` and `AAsset` calls) and
//! `vulkan_surface/mod.rs` (the Vulkan surface of an `ANativeWindow`); `app!` emits
//! `#[unsafe(no_mangle)]` into the app's crate.
//!
//! Strings cross as UTF-16 in both directions (`GetStringRegion` and `NewString`), never as
//! modified UTF-8, and every copy that may hold keyboard text or a clip is wiped once used.

// Clippy flags every `thread_local!` on Android as "can be made `const`", even one already
// `const { .. }`: the macro expands to the OS-key implementation there and the lint misreads
// it. The host's clippy still runs the lint on the same code.
#![cfg_attr(
    target_os = "android",
    allow(
        clippy::missing_const_for_thread_local,
        reason = "false positive on Android; the host's clippy still checks it"
    )
)]
// The modules are private: an app names only `app!`, `boot_time` (Android only), `AppConfig`, `LabScreen`,
// `ZeroOnFreeChoice`, `ZeroOnFree` and the renderer's `RendererConfig`, `RendererStage`,
// `StageChoice` and `BackendPreference`. Off
// Android the JNI exports that call into them are not compiled, so parts of them are reached
// only by tests there (the NDK clippy checks the same code for dead items);
// `expect` reports when that stops being so.
#[cfg_attr(
    not(target_os = "android"),
    expect(dead_code, reason = "reached only by the Android-only JNI exports")
)]
mod accessibility;
mod app_macro;
// The read's steps and checks are built on every target, so the host tests run them; the calls
// into the NDK and the JNI export that installs them are Android-only.
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "reached only by the Android-only NDK calls, the JNI export and tests"
    )
)]
mod assets;
mod boot_time;
#[cfg_attr(
    not(target_os = "android"),
    expect(dead_code, reason = "reached only by the Android-only JNI exports")
)]
mod host;
// The twin tests read every code in `ime`, so a host test build has none dead.
#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "reached only by the Android-only JNI exports")
)]
mod ime;
// The decode's steps and checks are built on every target, so the host tests run them; the calls
// into the NDK, which are what reaches them, are Android-only.
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "reached only by the Android-only NDK calls, the fuzz entries and tests"
    )
)]
mod image_decoder;
// The Android-only `install` is the one that `nativeCreate` calls.
#[cfg(target_os = "android")]
mod panic_hook;
// The kernel calls and `install` are reached only by the Android-only `nativeCreate`.
#[cfg(target_os = "android")]
mod page_lock;
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "reached only by the Android-only JNI exports and tests"
    )
)]
mod plugin_handles;
mod statistics;
#[cfg_attr(
    not(target_os = "android"),
    expect(dead_code, reason = "reached only by the Android-only JNI exports")
)]
mod system_fonts;
// The vsync callback's pure parts: the host reads the kept time on every build, the posting and
// the callback's arrival are reached only by the Android-only JNI exports and by tests.
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "posted only by the Android-only JNI exports and tests"
    )
)]
mod vsync;
// Made only by the Android-only JNI exports; host tests read its answers.
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(dead_code, reason = "made only by the Android-only JNI exports")
)]
mod vulkan_surface;

#[cfg(target_os = "android")]
pub use boot_time::boot_time;
/// The screens Framebind's own lab opens an app on,
/// [outside the version promise](framebind_host#what-is-promised).
pub use framebind_host::LabScreen;
pub use framebind_host::{AppConfig, ZeroOnFree, ZeroOnFreeChoice};
/// What an app asks of the renderer, passed with [`AppConfig::with_renderer`]; re-exported so an
/// app crate needs no dependency of its own for it.
pub use framebind_render::renderer_config::{
    BackendPreference, RendererConfig, RendererStage, StageChoice,
};

#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzz_entry;
#[cfg(target_os = "android")]
mod logcat;
#[cfg(test)]
mod test_support;

#[cfg(target_os = "android")]
mod jni_exports {
    use std::ffi::CStr;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::Path;
    use std::ptr;
    use std::sync::Arc;

    use accesskit_android::PlatformAction;
    use accesskit_android::jni as jni21;
    use framebind_core::HostValues;
    use framebind_render::backend::{RenderBackend, RenderError};
    use framebind_render::geometry::Size;
    use framebind_render::renderer_config::RendererConfig;
    use framebind_render::vulkan::VulkanBackend;
    use framebind_text::unwind::drop_panic_payload;
    use framebind_text::{FontCollection, TextError};
    use jni::objects::{JByteArray, JClass, JIntArray, JLongArray, JObject, JObjectArray, JString};
    use jni::sys::{self, JNI_FALSE, JNI_TRUE, jboolean, jfloat, jint, jlong, jobject, jstring};
    use jni::{Env, EnvUnowned};
    use ndk::native_window::NativeWindow;

    use framebind_core::plugin::PluginError;
    use framebind_host::app_config::check_zero_on_free;
    use framebind_host::files::HostFiles;
    use framebind_host::handles;
    use framebind_host::lab_property::{LAB_PROPERTY, MAX_PROP_VALUE_BYTES};
    use framebind_host::plugin_native::{
        MAX_ERROR_MESSAGE_CHARS, MAX_JNI_PAYLOAD, QueueNative, REPLY_OK, REPLY_PLUGIN_ERROR,
        call_id, reply_result,
    };
    use framebind_host::statistics::frame_stats_logged;
    use framebind_host::surface::{SurfaceSlot, SurfaceWindow, window_from_surface};
    use framebind_host::utf16::MAX_TEXT_UNITS;
    use zeroize::{Zeroize, Zeroizing};

    use crate::accessibility;
    use crate::host::values::{AccentArgb, CreateValues};
    use crate::host::{Host, PointerSample, init_guarded};
    use crate::image_decoder::AndroidDecoder;
    use crate::ime;
    use crate::logcat;
    use crate::plugin_handles::BridgeHandles;
    use crate::statistics::{FRAME_STATS_PROPERTY, GpuFacts, vulkan_log_line};
    use crate::system_fonts::{self, FONTS_DIR, FONTS_XML};
    use crate::vulkan_surface::AndroidSurface;
    use locale::system_locale;

    mod assets;
    mod autofill;
    mod choreographer;
    mod fling;
    mod host_values;
    mod keyboard;
    mod locale;

    unsafe extern "Rust" {
        /// The app's config, defined by the app's `cdylib` through [`app!`](crate::app). Only
        /// Android builds name it, so host test binaries, which have no app, link without it.
        fn __framebind_android_app() -> crate::AppConfig;
    }

    unsafe extern "C" {
        /// Bionic's system property read: copies the value of `name` (empty when unset) and its
        /// NUL into `value`, which holds at least [`MAX_PROP_VALUE_BYTES`] bytes, and returns its
        /// length.
        fn __system_property_get(
            name: *const std::ffi::c_char,
            value: *mut std::ffi::c_char,
        ) -> std::ffi::c_int;
    }

    /// A system property's value as the property service holds it, and how many bytes of
    /// `value` it fills (0 for an unset property).
    fn read_property(name: &CStr) -> ([u8; MAX_PROP_VALUE_BYTES], usize) {
        let mut value = [0u8; MAX_PROP_VALUE_BYTES];
        // SAFETY: `name` is a NUL-terminated C string, and `value` holds MAX_PROP_VALUE_BYTES
        // bytes, the most bionic writes for a value with its NUL.
        let len = unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr().cast()) };
        (
            value,
            usize::try_from(len).unwrap_or(0).min(MAX_PROP_VALUE_BYTES),
        )
    }

    /// Whether this host logs its `frames=` line: in a debug build, or when
    /// `statistics::FRAME_STATS_PROPERTY` reads `1`. `nativeCreate` reads it for the host, and
    /// `vulkan_backend` reads it again for the GPU's name on the `vulkan=` line.
    fn frame_stats_switch() -> bool {
        let (value, len) = read_property(FRAME_STATS_PROPERTY);
        frame_stats_logged(cfg!(debug_assertions), &value[..len])
    }

    /// The app's config with the lab property applied, when the app allows it: the renderer
    /// settings, and the app's lab root when `open` names a screen. A config that does not allow
    /// the lab override never has the property read. The check here is what keeps the system
    /// property from being read at all, and only this Android-only function reads it, so it
    /// cannot be tested on the host; `framebind_host::lab_property::merge` checks the same gate again, which
    /// the host tests cover, so a caller that passes a value never applies it to an app that
    /// did not allow it. The ignored pairs are logged as a count only
    /// (`framebind_host::lab_property::warning_line`).
    fn config_with_lab_property(config: crate::AppConfig, info: &dyn Fn(&str)) -> crate::AppConfig {
        if !config.renderer().allows_lab_override() {
            return config;
        }
        let (value, len) = read_property(LAB_PROPERTY);
        config.apply_lab_property(&value[..len], info)
    }

    /// What `nativeCreate` hands to Kotlin as a `Long`.
    struct App {
        host: Host,
        /// Our reference to the surface's window; released only after the
        /// backend that renders into it has been dropped.
        surface: SurfaceSlot<Window>,
        /// The vsync callback of API 33 and later, once `nativeVsyncStart` started it
        /// (`choreographer`).
        vsync: Option<Arc<choreographer::Vsync>>,
        /// The asset reader's owner, once `nativeSetAssets` installed it. Declared after
        /// `host`: fields drop in order, so the app's drop closes its image pool first, then
        /// this closes the reader, waits for the reads inside the NDK's calls and deletes the
        /// reference to the Java `AssetManager`, on this (the main) thread.
        assets: Option<assets::HeldAssets>,
    }

    impl Drop for App {
        fn drop(&mut self) {
            // First: a callback still posted does nothing from here on, and the reference to
            // the activity goes.
            if let Some(vsync) = self.vsync.take() {
                vsync.shut_down();
            }
            self.surface.release(self.host.core_mut());
            self.host.core_mut().app_mut().set_asset_reader(None);
        }
    }

    /// A reference to a native window: `SurfaceWindow` is `framebind-host`'s trait and
    /// `NativeWindow` is `ndk`'s type, so Rust allows the impl only on a type of this crate.
    struct Window(NativeWindow);

    impl SurfaceWindow for Window {
        /// The same `ANativeWindow`: a window surface replaced while valid keeps its Java
        /// `Surface` object but hands out another native window. Our reference keeps the old
        /// one alive, so its address cannot be reused by the new one.
        fn same_window(&self, other: &Self) -> bool {
            self.0.ptr() == other.0.ptr()
        }
    }

    /// `surface`'s native window, with a reference of its own (released when dropped); `None`
    /// for a null `surface`, which is never passed to `ANativeWindow_fromSurface`.
    fn native_window(env: &EnvUnowned<'_>, surface: &JObject<'_>) -> Option<Window> {
        // ndk names the JNIEnv type from jni-sys 0.3 and jni from 0.4; both
        // are the same C `JNIEnv*`, so the pointer cast is exact.
        let raw_env = env.as_raw().cast();
        let window = window_from_surface(surface.is_null(), || {
            // SAFETY: `raw_env` is this call's JNIEnv and `surface` a live, non-null
            // android.view.Surface (`window_from_surface` checked it); the result holds its
            // own reference.
            unsafe { NativeWindow::from_surface(raw_env, surface.as_raw()) }.map(Window)
        });
        if window.is_none() {
            logcat::error("render_error=NoWindow");
        }
        window
    }

    /// A Vulkan backend drawing into `window` at `size`; logs the Vulkan version, or the error.
    /// While the frame statistics are logged (`frame_stats_switch`) the version line also names
    /// the GPU, its driver version, whether the opaque path keeps paint order by depth
    /// (`depth=1|0`) and whether the device was made with `occlusionQueryPrecise`
    /// (`occlusion_precise=1|0`), all device facts.
    fn vulkan_backend(
        window: &Window,
        size: Size,
        config: &RendererConfig,
    ) -> Result<Box<dyn RenderBackend>, RenderError> {
        // SAFETY: `AndroidSurface::new`'s duty: the `SurfaceSlot` keeps `window` (its reference)
        // until the backend drawing into it has been dropped (`SurfaceSlot::release` detaches
        // the host first), and this surface makes that one backend only. ndk's `ptr()` is a
        // `NonNull`: `native_window` returns no window for a null `Surface`, and ndk returns
        // none for a null `ANativeWindow`.
        let surface = unsafe { AndroidSurface::new(window.0.ptr().cast()) };
        // SAFETY: `VulkanBackend::new`'s duty: the surface's window is `window`, kept alive as
        // above until the backend is dropped.
        match unsafe { VulkanBackend::new(&surface, size, config) } {
            Ok(backend) => {
                let gpu = frame_stats_switch().then(|| GpuFacts {
                    name: backend.device_name(),
                    driver: backend.driver_version(),
                    depth: backend.uses_depth(),
                    occlusion_precise: backend.occlusion_precise(),
                });
                logcat::info(&vulkan_log_line(backend.vulkan_version(), gpu));
                Ok(Box::new(backend))
            }
            Err(e) => {
                // A fixed word, never the device's code.
                logcat::error(&format!(
                    "render_error={}",
                    framebind_host::render_thread::error_kind(&e)
                ));
                Err(e)
            }
        }
    }

    /// Runs `body`, turning a panic into `fallback` and a logged error kind (the entry's
    /// name, never the panic's message). The payload is dropped first, with
    /// [`drop_panic_payload`], so one whose `Drop` panics does not unwind across JNI.
    fn guarded<T>(entry: &str, fallback: T, body: impl FnOnce() -> T) -> T {
        catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|payload| {
            drop_panic_payload(payload);
            logcat::error(&format!("panic={entry}"));
            fallback
        })
    }

    /// The handle Kotlin keeps for `app` (`handles`), or 0 when the UI thread already holds
    /// `handles::MAX_LIVE_HOSTS` hosts (logged as `render_error=TooManyHosts`; `app` is
    /// dropped).
    fn hand_out(app: App) -> jlong {
        let raw = Box::into_raw(Box::new(app));
        // SAFETY: `raw` comes from `Box::into_raw` of an `App` just above. Once registered it
        // is freed only by `nativeDestroy`, after `handles::release` returns it, so it stays
        // live while the table hands it out; this function keeps no copy, so only the table's
        // guards reach it.
        if let Some(handle) = unsafe { handles::register(raw.cast()) } {
            return handle;
        }
        logcat::error("render_error=TooManyHosts");
        // SAFETY: `raw` came from `Box::into_raw` just above and the table refused it, so
        // nothing else holds it.
        drop(unsafe { Box::from_raw(raw) });
        0
    }

    /// The host `handle` names, when it names a live one on this thread (`handles::lookup`):
    /// 0, a destroyed host's handle, a handle passed on another thread and a host another
    /// entry holds now (a nested entry) find `None`. The guard marks the host in use until it
    /// drops, so `nativeDestroy` frees nothing meanwhile. Each entry drops it before it
    /// returns: a guard kept past its entry would leave later entries finding nothing and the
    /// host's destroy leaking it.
    fn app(handle: jlong) -> Option<AppRef> {
        handles::lookup(handle).map(AppRef)
    }

    /// One JNI entry's hold on its host: the only reference to it while it lives.
    struct AppRef(handles::InUse);

    impl std::ops::Deref for AppRef {
        type Target = App;

        fn deref(&self) -> &App {
            // SAFETY: `handles::register`'s duty: its one caller outside tests, `hand_out`,
            // passes addresses from `Box::into_raw` of an `App`, frees one the table took only
            // after `handles::release` returns it, and keeps no other use of it. `release`
            // refuses a host while an `InUse` holds it, so `nativeDestroy` cannot free it under
            // this guard; `lookup` refuses a second guard for the same host, so no `&mut` to it
            // exists elsewhere.
            unsafe { &*self.0.host().cast::<App>() }
        }
    }

    impl std::ops::DerefMut for AppRef {
        fn deref_mut(&mut self) -> &mut App {
            // SAFETY: as in `deref`: the host is live while this guard is, and this guard is
            // the only one, so this is the only reference to it.
            unsafe { &mut *self.0.host().cast::<App>() }
        }
    }

    fn size(width: jint, height: jint) -> Size {
        Size {
            w: u32::try_from(width).unwrap_or(0),
            h: u32::try_from(height).unwrap_or(0),
        }
    }

    /// `font_path` is the font Kotlin picked; it is used alone when `/system/etc/fonts.xml` is
    /// missing or unusable. Otherwise the system fallback chain is used (spec §4.3), its
    /// fallback files read on a worker thread, so the first Japanese character or emoji never
    /// waits on a 32 MB file on the UI thread (O-M29). Until a file arrives its text shows the
    /// primary font's `.notdef`; `Host::frame` keeps frames coming while one is owed and lays
    /// the text out again when it comes.
    ///
    /// `info` (the slots of `HostValues.kt`), `version_code`, `os_level` and the accent pair
    /// are the host values Kotlin read; with the system locale read here, each part is checked
    /// (`host::values::host_values`), a refused part is left out with one fixed log line that
    /// names its slot or part, and the rest reach the app before its root is built
    /// (`AppConfig::with_host_values`).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeCreate<'caller>(
        mut env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        font_path: JString<'caller>,
        info: JObjectArray<'caller, JString<'caller>>,
        version_code: jlong,
        os_level: jint,
        accent_light: jint,
        accent_dark: jint,
        has_accent: jboolean,
    ) -> jlong {
        guarded("nativeCreate", 0, || {
            // First, so that a panic anywhere below, the app's build included, prints its
            // location and not its message (`panic_hook`).
            crate::panic_hook::install();
            // Before the app is built, so every secret buffer it makes is locked.
            crate::page_lock::install();
            let found = env
                .with_env_no_catch(|env| -> jni::errors::Result<_> {
                    // The locale and the info array first: neither leaves a Java exception
                    // pending.
                    let tag = system_locale(env);
                    let slots = host_values::read_info(env, &info);
                    Ok((font_path.try_to_string(env).ok(), tag, slots))
                })
                .into_outcome();
            let jni::Outcome::Ok((path, tag, slots)) = found else {
                logcat::error("font_error=BadPath");
                return 0;
            };
            let values = crate::host::values::host_values(
                &CreateValues {
                    info: slots.as_deref(),
                    version_code,
                    os_level,
                    locale_tag: tag.as_deref(),
                    accent: AccentArgb {
                        light: accent_light,
                        dark: accent_dark,
                        has: has_accent,
                    },
                },
                &logcat::error,
            );
            let single = || match &path {
                Some(path) => system_fonts::load_font_file(Path::new(path)),
                None => {
                    logcat::error("font_error=BadPath");
                    Err(TextError::Io(std::io::ErrorKind::InvalidInput))
                }
            };
            // The worker's notification has nothing to do: waking the UI thread's frame loop
            // from another thread would take a call into Java, and the host already polls
            // each frame while an answer is owed.
            let fonts = system_fonts::load_in_background(
                Path::new(FONTS_XML),
                Path::new(FONTS_DIR),
                tag.as_deref()
                    .filter(|t| system_fonts::is_usable_locale_tag(t)),
                single,
                || {},
            );
            match fonts {
                Ok((fonts, source)) => {
                    logcat::info(source.log_line());
                    start_app(fonts, values)
                }
                Err(e) => {
                    logcat::error(&format!("font_error={e:?}"));
                    0
                }
            }
        })
    }

    /// Builds the app with `fonts` and `values` and hands out its host (`hand_out`); 0 when it
    /// could not start.
    fn start_app(fonts: FontCollection, values: HostValues) -> jlong {
        let log: crate::host::Log = Arc::new(logcat::info);
        let errors: crate::host::Log = Arc::new(logcat::error);
        // A panic while building the app is not a font problem: it is logged as
        // `render_error=AppInit`, and Kotlin shows its generic start-up message. A config that
        // does not come from `app!` is refused before it is built (`check_zero_on_free`), with
        // its own fixed line and the same message.
        let started = init_guarded(&errors, || {
            // SAFETY: `app!`'s expansion defines this symbol with this declaration's exact
            // signature, returning this crate's `AppConfig` through `$crate`; a definition
            // written by hand needs `#[unsafe(no_mangle)]`, and its author takes on the same
            // signature. One rustc builds the app crate and this crate into one library, so the
            // types and the Rust ABI agree. If nothing defines the symbol, the library fails to
            // link (`-Wl,--no-undefined`) or to load, and this call never runs.
            let config = unsafe { __framebind_android_app() };
            check_zero_on_free(config, &logcat::info).map(|config| {
                let config = config_with_lab_property(config, &logcat::info);
                Host::new(fonts, log, config.with_host_values(values))
            })
        });
        let mut host = match started {
            Some(Ok(host)) => host,
            Some(Err(refusal)) => {
                logcat::error(refusal.log_line());
                return 0;
            }
            None => return 0,
        };
        host.set_frame_stats_logged(frame_stats_switch());
        let app = host.core_mut().app_mut();
        app.set_image_decoder(Some(Arc::new(AndroidDecoder)));
        app.set_file_reader(Some(Arc::new(HostFiles::new())));
        hand_out(App {
            host,
            surface: SurfaceSlot::default(),
            vsync: None,
            assets: None,
        })
    }

    /// `surfaceCreated`: draws into `surface` from now on. False when the renderer cannot
    /// start on it (no window, or Vulkan failed; logged as `render_error=…`).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeSurfaceCreated<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        surface: JObject<'caller>,
        width: jint,
        height: jint,
    ) -> jboolean {
        guarded("nativeSurfaceCreated", JNI_FALSE, || {
            let Some(mut held) = app(host) else {
                return JNI_FALSE;
            };
            let app = &mut *held;
            let Some(window) = native_window(&env, &surface) else {
                app.surface.release(app.host.core_mut());
                return JNI_FALSE;
            };
            let created = app.surface.create(
                app.host.core_mut(),
                window,
                size(width, height),
                vulkan_backend,
            );
            to_jboolean(created.is_ok())
        })
    }

    /// `surfaceChanged`: the same native window resizes; another one (a window surface the
    /// system replaced while valid, which comes as a change only) or a first one is drawn into
    /// from now on, as `nativeSurfaceCreated`, whose false this returns too.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeSurfaceChanged<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        surface: JObject<'caller>,
        width: jint,
        height: jint,
    ) -> jboolean {
        guarded("nativeSurfaceChanged", JNI_FALSE, || {
            let Some(mut held) = app(host) else {
                return JNI_FALSE;
            };
            let app = &mut *held;
            let Some(window) = native_window(&env, &surface) else {
                app.surface.release(app.host.core_mut());
                return JNI_FALSE;
            };
            let changed = app.surface.change(
                app.host.core_mut(),
                window,
                size(width, height),
                vulkan_backend,
            );
            to_jboolean(changed.is_ok())
        })
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeSurfaceDestroyed<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) {
        guarded("nativeSurfaceDestroyed", (), || {
            if let Some(app) = app(host).as_deref_mut() {
                app.surface.release(app.host.core_mut());
            }
        });
    }

    /// The number of the last frame handed to the renderer (`Host::submitted_frames`).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeSubmittedFrames<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) -> jlong {
        guarded("nativeSubmittedFrames", 0, || {
            app(host).as_deref_mut().map_or(0, |app| {
                i64::try_from(app.host.submitted_frames()).unwrap_or(i64::MAX)
            })
        })
    }

    /// The number of the newest frame presented (`Host::presented_frames`); `Long.MAX_VALUE`
    /// when no frame will come (no renderer, or it stopped), so nothing waits. Never blocks.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePresentedFrames<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) -> jlong {
        guarded("nativePresentedFrames", i64::MAX, || {
            app(host).as_deref_mut().map_or(i64::MAX, |app| {
                i64::try_from(app.host.presented_frames()).unwrap_or(i64::MAX)
            })
        })
    }

    /// Whether the page under the system bars is dark (`Host::page_dark`).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePageDark<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) -> jboolean {
        guarded("nativePageDark", JNI_FALSE, || {
            to_jboolean(
                app(host)
                    .as_deref_mut()
                    .is_some_and(|app| app.host.page_dark()),
            )
        })
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeFrame<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        frame_time_nanos: jlong,
    ) -> jboolean {
        guarded("nativeFrame", JNI_FALSE, || {
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.frame(frame_time_nanos))
        })
    }

    /// `onTrimMemory(level)`: under memory pressure the text caches go (see
    /// `Host::trim_memory`). True when a frame is wanted.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeTrimMemory<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        level: jint,
    ) -> jboolean {
        guarded("nativeTrimMemory", JNI_FALSE, || {
            // Any level is checked by `Host::trim_memory`.
            to_jboolean(
                app(host)
                    .as_deref_mut()
                    .is_some_and(|app| app.host.trim_memory(level)),
            )
        })
    }

    /// The next timer deadline in ns on the frame clock, or -1 for none; a past time ("now")
    /// while plugin work waits for the UI thread (see `Host::next_deadline_ns`). A deadline
    /// below 0 (never expected: frame and event times are positive) is reported as 0, "now".
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeNextDeadlineNanos<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) -> jlong {
        guarded("nativeNextDeadlineNanos", -1, || {
            app(host)
                .and_then(|app| app.host.next_deadline_ns())
                .map_or(-1, |t| t.max(0))
        })
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeTouch<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        action: jint,
        pointer_id: jint,
        tool_type: jint,
        x: jfloat,
        y: jfloat,
        event_time_nanos: jlong,
        flags: jint,
    ) -> jboolean {
        guarded("nativeTouch", JNI_FALSE, || {
            // `Host::touch` checks the values; it reads two bits of `flags`.
            let sample = PointerSample::new(action, pointer_id, tool_type, x, y, event_time_nanos)
                .with_flags(flags);
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.touch(sample))
        })
    }

    /// One back event (`kind` is a `HostActivity.BACK_*` constant). True when the app handled
    /// it; false leaves it to the platform.
    ///
    /// A panic while handling it returns false, on purpose: for an `Invoked` back the
    /// platform's default runs and the Activity finishes. An app whose back handler panics may
    /// be in any state, and leaving it is the one way out the user always has; claiming the
    /// back instead could trap them on a screen that can no longer pop.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeBack<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        kind: jint,
        fraction: jfloat,
        edge: jint,
    ) -> jboolean {
        guarded("nativeBack", JNI_FALSE, || {
            // `Host::back` checks the kind, the fraction and the edge.
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.back(kind, fraction, edge))
        })
    }

    /// Whether the app would handle a back now; Kotlin registers its back callback only then.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeCanGoBack<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) -> jboolean {
        guarded("nativeCanGoBack", JNI_FALSE, || {
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.can_go_back())
        })
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeConfig<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        density: jfloat,
        font_scale: jfloat,
        font_weight_adjustment: jint,
        dark: jboolean,
    ) -> jboolean {
        guarded("nativeConfig", JNI_FALSE, || {
            // `Host::config` checks the density, the font scale and the font weight adjustment.
            app(host).as_deref_mut().is_some_and(|app| {
                app.host
                    .config(density, font_scale, font_weight_adjustment, dark)
            })
        })
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeInsets<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        left: jint,
        top: jint,
        right: jint,
        bottom: jint,
    ) -> jboolean {
        guarded("nativeInsets", JNI_FALSE, || {
            // `Host::insets` clamps the values.
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.insets(left, top, right, bottom))
        })
    }

    fn to_jboolean(b: bool) -> jboolean {
        if b { JNI_TRUE } else { JNI_FALSE }
    }

    /// UTF-16 units from Java. They may be a password, so they are wiped when dropped (a
    /// panic included).
    struct Units(Vec<u16>);

    impl Drop for Units {
        fn drop(&mut self) {
            self.0.zeroize();
        }
    }

    /// `s`'s UTF-16 units, read with `GetStringLength` and `GetStringRegion` (the `jni` crate
    /// reads strings only as modified UTF-8). `None` for a null string, one longer than
    /// [`MAX_TEXT_UNITS`] (refused before anything is copied), or a Java exception (cleared:
    /// the call is rejected, and Kotlin gets its usual answer).
    ///
    /// # Safety
    /// `env` is this call's JNIEnv, with no exception pending, and `s` is null or a live
    /// `java.lang.String` reference.
    unsafe fn read_utf16(env: *mut sys::JNIEnv, s: jstring) -> Option<Units> {
        if s.is_null() {
            return None;
        }
        // SAFETY: caller contract: `env` points at the VM's function table, which outlives
        // the call, and `s` is a live string. `GetStringRegion` writes exactly `len` units,
        // the buffer's length.
        unsafe {
            let jni = &**env;
            let len = (jni.v1_1.GetStringLength)(env, s);
            let n = usize::try_from(len).ok().filter(|&n| n <= MAX_TEXT_UNITS)?;
            let mut units = Units(vec![0; n]);
            (jni.v1_2.GetStringRegion)(env, s, 0, len, units.0.as_mut_ptr());
            if (jni.v1_2.ExceptionCheck)(env) != JNI_FALSE {
                (jni.v1_1.ExceptionClear)(env);
                return None;
            }
            Some(units)
        }
    }

    /// `s` as a new `java.lang.String`, made with `NewString` from UTF-16; the UTF-16 copy is
    /// wiped. Null when Java could not make it (its exception is cleared).
    ///
    /// # Safety
    /// `env` is this call's JNIEnv, with no exception pending.
    unsafe fn java_string(env: *mut sys::JNIEnv, s: &str) -> jstring {
        // Allocated once at its final size, so no reallocation leaves an unwiped copy.
        let mut units = Units(Vec::with_capacity(s.encode_utf16().count()));
        units.0.extend(s.encode_utf16());
        let Ok(len) = sys::jsize::try_from(units.0.len()) else {
            return ptr::null_mut();
        };
        // SAFETY: caller contract; `NewString` copies `len` units from the buffer.
        unsafe {
            let jni = &**env;
            let string = (jni.v1_1.NewString)(env, units.0.as_ptr(), len);
            if (jni.v1_2.ExceptionCheck)(env) != JNI_FALSE {
                (jni.v1_1.ExceptionClear)(env);
                return ptr::null_mut();
            }
            string
        }
    }

    /// Runs `f` with this call's `Env`; false when it fails, with any Java exception cleared.
    fn with_env(
        env: &mut EnvUnowned<'_>,
        f: impl FnOnce(&mut Env<'_>) -> jni::errors::Result<bool>,
    ) -> bool {
        let done = env
            .with_env_no_catch(|env| -> jni::errors::Result<bool> {
                let done = f(env);
                if env.exception_check() {
                    env.exception_clear();
                }
                done
            })
            .into_outcome();
        matches!(done, jni::Outcome::Ok(true))
    }

    /// One keyboard call (`ime::OP_*`). `text` is read as UTF-16 and decoded strictly; a bad
    /// value rejects the call. True when a frame is wanted.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeImeEdit<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        op: jint,
        text: JString<'caller>,
        a: jint,
        b: jint,
    ) -> jboolean {
        guarded("nativeImeEdit", JNI_FALSE, || {
            // `Host::ime_edit` checks the values.
            let Some(mut held) = app(host) else {
                return JNI_FALSE;
            };
            let app = &mut *held;
            let raw = text.as_raw();
            let units = if raw.is_null() {
                None
            } else {
                // SAFETY: this call's env, and the string Kotlin passed.
                match unsafe { read_utf16(env.as_raw(), raw) } {
                    Some(units) => Some(units),
                    None => return JNI_FALSE,
                }
            };
            let text = units.as_ref().map(|u| u.0.as_slice());
            to_jboolean(app.host.ime_edit(op, text, a, b))
        })
    }

    /// A keyboard text query (`ime::TEXT_*`), or null without a focused field.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeImeText<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        which: jint,
        n: jint,
    ) -> jstring {
        guarded("nativeImeText", ptr::null_mut(), || {
            // `Host::ime_text` checks the values.
            let Some(mut text) = app(host)
                .as_deref_mut()
                .and_then(|app| app.host.ime_text(which, n))
            else {
                return ptr::null_mut();
            };
            // SAFETY: this call's env.
            let string = unsafe { java_string(env.as_raw(), &text) };
            text.zeroize();
            string
        })
    }

    /// Writes `[inputType, imeOptions, selStart, selEnd]` to `out` (length at least 4). False
    /// without a focused field.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeEditorInfo<'caller>(
        mut env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        out: JIntArray<'caller>,
    ) -> jboolean {
        guarded("nativeEditorInfo", JNI_FALSE, || {
            let Some(info) = app(host)
                .as_deref_mut()
                .and_then(|app| app.host.editor_info())
            else {
                return JNI_FALSE;
            };
            to_jboolean(with_env(&mut env, |env| {
                if out.len(env)? < info.len() {
                    return Ok(false);
                }
                out.set_region(env, 0, &info)?;
                Ok(true)
            }))
        })
    }

    /// One key press (`KeyEvent` code, meta state, `getUnicodeChar(metaState)` with a dead
    /// key's `COMBINING_ACCENT` kept, whether it is a repeat and whether a soft keyboard sent
    /// it). Answers `ime::KEY_HANDLED` when the UI handled it (otherwise it goes on to the
    /// platform) and `ime::KEY_FRAME` when a frame is wanted (see `Host::key`).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeKey<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        key_code: jint,
        meta_state: jint,
        unicode_char: jint,
        repeat: jboolean,
        soft: jboolean,
    ) -> jint {
        guarded("nativeKey", 0, || {
            // `Host::key` checks the values.
            app(host).as_deref_mut().map_or(0, |app| {
                app.host
                    .key(key_code, meta_state, unicode_char, repeat, soft)
                    .bits()
            })
        })
    }

    /// The clipboard's text, after a Paste request. True when the focused field took it.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePaste<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        text: JString<'caller>,
    ) -> jboolean {
        guarded("nativePaste", JNI_FALSE, || {
            // `Host::paste` decodes the text strictly.
            let Some(mut held) = app(host) else {
                return JNI_FALSE;
            };
            let app = &mut *held;
            // SAFETY: this call's env, and the string Kotlin passed.
            let Some(units) = (unsafe { read_utf16(env.as_raw(), text.as_raw()) }) else {
                return JNI_FALSE;
            };
            to_jboolean(app.host.paste(&units.0))
        })
    }

    /// The clipboard took the Copy request with `serial`: a cut's text goes now. True when a
    /// field changed.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeCopied<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        serial: jlong,
    ) -> jboolean {
        guarded("nativeCopied", JNI_FALSE, || {
            // `Host::copied` checks the serial.
            to_jboolean(
                app(host)
                    .as_deref_mut()
                    .is_some_and(|app| app.host.copied(serial)),
            )
        })
    }

    /// The next platform request: `[kind, a, b, c, d]` (`Request::numbers`) in `out`, whose
    /// length is at least `ime::REQUEST_ARRAY_LENGTH`, and, for a request that carries a text
    /// (a copy's text, a link to open, a text to share), that text as the return. Kind
    /// `ime::REQUEST_NONE` when there is none. A bad `out` takes nothing.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeTakeRequest<'caller>(
        mut env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        out: JLongArray<'caller>,
    ) -> jstring {
        guarded("nativeTakeRequest", ptr::null_mut(), || {
            let Some(mut held) = app(host) else {
                return ptr::null_mut();
            };
            let app = &mut *held;
            // Checked before a request is taken, so none is lost to a bad array.
            if !with_env(&mut env, |env| {
                Ok(out.len(env)? >= ime::REQUEST_ARRAY_LENGTH)
            }) {
                return ptr::null_mut();
            }
            let request = app.host.take_request();
            let numbers = match &request {
                Some(r) => r.numbers(),
                None => [jlong::from(ime::REQUEST_NONE), 0, 0, 0, 0],
            };
            // The length was checked above, so this fails only if the VM does (out of memory).
            // The request is then dropped: Kotlin, which reset `out[0]` to -1, sees none, and a
            // lost copy or keyboard update is better than a request handed over half written.
            if !with_env(&mut env, |env| {
                out.set_region(env, 0, &numbers).map(|()| true)
            }) {
                return ptr::null_mut();
            }
            // The request (and with it a copy's text, a link or a shared text) is wiped when it
            // drops, after this.
            match request.as_ref().and_then(|r| r.text.as_deref()) {
                // Null only when Java is out of memory: Kotlin then skips this copy, link or
                // share. Not retried, as these would be the last things to fix in that state.
                // SAFETY: this call's env.
                Some(text) => unsafe { java_string(env.as_raw(), text) },
                None => ptr::null_mut(),
            }
        })
    }

    /// Whether the Activity is started (`onStart` true, `onStop` false).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeForeground<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        foreground: jboolean,
    ) {
        guarded("nativeForeground", (), || {
            if let Some(app) = app(host).as_deref_mut() {
                app.host.foreground(foreground);
            }
        });
    }

    /// Whether the app should use less: the battery saver is on or the device is of a
    /// low-memory class (see `Host::power_saving`). Called before the first frame and on
    /// every change. True when the value changed, so a frame is wanted.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePowerSaving<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        saving: jboolean,
    ) -> jboolean {
        guarded("nativePowerSaving", JNI_FALSE, || {
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.power_saving(saving))
        })
    }

    /// Whether the user turned animations off: the platform's animator duration scale is 0
    /// (see `Host::reduce_motion`). Called before the first frame and on every change. True
    /// when the value changed, so a frame is wanted.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeReduceMotion<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        reduce: jboolean,
    ) -> jboolean {
        guarded("nativeReduceMotion", JNI_FALSE, || {
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.reduce_motion(reduce))
        })
    }

    /// Runs `f` with AccessKit's jni 0.21 view of this call's env and of `object`; `None` when
    /// the env is null. Both views live for `f` only, so neither outlives the call.
    fn with_jni21<R>(
        env: &EnvUnowned<'_>,
        object: &JObject<'_>,
        f: impl FnOnce(&mut jni21::JNIEnv<'_>, &jni21::objects::JObject<'_>) -> R,
    ) -> Option<R> {
        // jni 0.21 names the JNIEnv type from jni-sys 0.3.1 and jni 0.22 from 0.4; both are the
        // C `JNIEnv*`, so the pointer cast is exact (as for ndk in nativeSurfaceCreated).
        // SAFETY: `env` is this call's JNIEnv, used on this thread and within the call only;
        // `from_raw` rejects a null one.
        let mut env21 = unsafe { jni21::JNIEnv::from_raw(env.as_raw().cast()) }.ok()?;
        // SAFETY: jni-sys 0.3.1 re-exports 0.4's `_jobject`, so a `jobject` is the same type in
        // both. `object` is a live local reference (or null) for this call; the 0.21 wrapper
        // never deletes it and does not escape `f`.
        let object21 = unsafe { jni21::objects::JObject::from_raw(object.as_raw()) };
        Some(f(&mut env21, &object21))
    }

    /// [`guarded`] for the calls into AccessKit, which unwraps every JNI result: a Java
    /// exception there becomes a panic, caught here, with the exception still pending. It is
    /// cleared, so it is not thrown at the framework's caller (TalkBack's node query, a hover),
    /// which would crash the app.
    fn guarded_a11y<T>(
        env: &EnvUnowned<'_>,
        entry: &str,
        fallback: T,
        body: impl FnOnce() -> T,
    ) -> T {
        let out = guarded(entry, fallback, body);
        let raw = env.as_raw();
        // SAFETY: this call's env; both functions may be called with an exception pending.
        unsafe {
            let jni = &**raw;
            if (jni.v1_2.ExceptionCheck)(raw) != JNI_FALSE {
                (jni.v1_1.ExceptionClear)(raw);
            }
        }
        out
    }

    /// `AccessibilityNodeProvider.createAccessibilityNodeInfo` for `view` (the
    /// `HostView`): a new `AccessibilityNodeInfo`, or null for a bad or unknown id. Events
    /// it queues wait for `nativeA11yFlush`.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeA11yNodeInfo<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        view: JObject<'caller>,
        virtual_id: jint,
    ) -> jobject {
        guarded_a11y(&env, "nativeA11yNodeInfo", ptr::null_mut(), || {
            if accessibility::virtual_id(virtual_id).is_none() {
                return ptr::null_mut();
            }
            let Some(mut held) = app(host) else {
                return ptr::null_mut();
            };
            let app = &mut *held;
            with_jni21(&env, &view, |env, view| {
                app.host.a11y_node_info(env, view, virtual_id).into_raw()
            })
            .unwrap_or(ptr::null_mut())
        })
    }

    /// `AccessibilityNodeProvider.findFocus(focusType)` for `view`: the node with the input
    /// focus or TalkBack's cursor, or null.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeA11yFindFocus<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        view: JObject<'caller>,
        focus_type: jint,
    ) -> jobject {
        guarded_a11y(&env, "nativeA11yFindFocus", ptr::null_mut(), || {
            if accessibility::focus_type(focus_type).is_none() {
                return ptr::null_mut();
            }
            let Some(mut held) = app(host) else {
                return ptr::null_mut();
            };
            let app = &mut *held;
            with_jni21(&env, &view, |env, view| {
                app.host.a11y_find_focus(env, view, focus_type).into_raw()
            })
            .unwrap_or(ptr::null_mut())
        })
    }

    /// `AccessibilityNodeProvider.performAction`: true when it was carried out. False for a bad
    /// id, an action the node does not offer, a `Bundle` without the values the action needs,
    /// or an action the app refused; its events are then dropped, not raised.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeA11yAction<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        virtual_id: jint,
        action: jint,
        arguments: JObject<'caller>,
    ) -> jboolean {
        guarded_a11y(&env, "nativeA11yAction", JNI_FALSE, || {
            if accessibility::virtual_id(virtual_id).is_none() {
                return JNI_FALSE;
            }
            // A selection move shows in the adapter before the app is asked, and is undone if
            // the app refuses.
            let optimistic = accessibility::optimistic(action);
            // The Bundle is read before the host is borrowed. AccessKit checks what it holds
            // (a selection beyond the text, an unknown granularity) against its tree.
            let Some(action) = with_jni21(&env, &arguments, |env, arguments| {
                PlatformAction::from_java(env, action, arguments)
            })
            .flatten() else {
                return JNI_FALSE;
            };
            let Some(mut held) = app(host) else {
                return JNI_FALSE;
            };
            let app = &mut *held;
            to_jboolean(app.host.a11y_action(virtual_id, optimistic, &action))
        })
    }

    /// A hover event in view px (`MotionEvent.getActionMasked`, `getX`, `getY`): true when
    /// accessibility took it. Kotlin sends hovers only while touch exploration is on.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeA11yHover<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        action: jint,
        x: jfloat,
        y: jfloat,
    ) -> jboolean {
        guarded("nativeA11yHover", JNI_FALSE, || {
            // `Host::a11y_hover` checks the values.
            to_jboolean(
                app(host)
                    .as_deref_mut()
                    .is_some_and(|app| app.host.a11y_hover(action, x, y)),
            )
        })
    }

    /// Raises the accessibility events queued since the last flush, by any call into the host
    /// (a frame included), on `view`.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeA11yFlush<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        view: JObject<'caller>,
    ) {
        guarded_a11y(&env, "nativeA11yFlush", (), || {
            // The host borrow ends with this statement: raising an event can call back into
            // the node provider, which borrows the host again.
            let Some(events) = app(host).as_deref_mut().map(|app| app.host.a11y_events()) else {
                return;
            };
            if events.is_empty() {
                return;
            }
            with_jni21(&env, &view, |env, view| {
                for events in events {
                    events.raise(env, view);
                }
            });
        });
    }

    /// Accessibility was turned off: the adapter and what it holds are dropped (see
    /// `Host::a11y_deactivate`).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeA11yDeactivate<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) {
        guarded("nativeA11yDeactivate", (), || {
            if let Some(app) = app(host).as_deref_mut() {
                app.host.a11y_deactivate();
            }
        });
    }

    /// Main thread. Frees the host `host` names. A refused destroy (from a thread that does
    /// not own the host, or while an entry holds it) frees nothing and leaves the handle
    /// live: the host stays alive and keeps its place under `handles::MAX_LIVE_HOSTS`, and a
    /// later destroy on its own thread, with no entry holding it, frees it and gives the place
    /// back. Leaking is the safe choice; a free there would be a use after free.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeDestroy<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) {
        guarded("nativeDestroy", (), || {
            if let Some(ptr) = handles::release(host) {
                // SAFETY: the table held `ptr` from `Box::into_raw` in `hand_out`, and
                // `release` just removed it, so no later entry reaches it and this is its
                // only free; `release` refuses a host an entry holds, so no reference to it
                // is live.
                drop(unsafe { Box::from_raw(ptr.cast::<App>()) });
            } else if host != 0 {
                // Refused, and the host is kept: freed under a live entry, or from a thread
                // that does not own it, it would be used after free. A host destroyed on
                // another thread leaks; the line says so, with no data.
                logcat::error(if handles::is_in_use(host) {
                    "render_error=DestroyInUse"
                } else {
                    "render_error=DestroyWrongThread"
                });
            }
        });
    }

    // The plugin channel (`plugin_native`). Kotlin's bridge holds one handle from
    // `nativePluginBridge`: a number in `PLUGIN_BRIDGES`, whose entry holds an
    // `Arc<QueueNative>` reference of its own, beside the host's, so the queue and the app's
    // bridge outlive the host while Kotlin's threads may still use them (a late reply then
    // finds no call and is dropped). The handle functions never touch the host.

    /// The longest error message read from Java, in UTF-16 units: enough for
    /// [`MAX_ERROR_MESSAGE_CHARS`] chars of two units each. The rest is never copied.
    const MAX_MESSAGE_UNITS: usize = 2 * MAX_ERROR_MESSAGE_CHARS;

    /// The plugin queues Kotlin holds, by handle (`plugin_handles`): `nativePluginBridge`
    /// registers one, each plugin entry looks its handle up and works on a clone, and
    /// `nativePluginRelease` removes it. A zero, unknown or released handle finds nothing.
    static PLUGIN_BRIDGES: BridgeHandles<QueueNative> = BridgeHandles::new();

    /// The first `max` UTF-16 units of `s` at most (the rest is never copied); `None` for a
    /// null string or a Java exception (cleared).
    ///
    /// # Safety
    /// `env` is this call's JNIEnv, with no exception pending, and `s` is null or a live
    /// `java.lang.String` reference.
    unsafe fn read_utf16_head(env: *mut sys::JNIEnv, s: jstring, max: usize) -> Option<Units> {
        if s.is_null() {
            return None;
        }
        // SAFETY: caller contract, as in `read_utf16`; `GetStringRegion` writes exactly `n`
        // units, the buffer's length, and `n` is at most the string's length.
        unsafe {
            let jni = &**env;
            let len = (jni.v1_1.GetStringLength)(env, s);
            let n = usize::try_from(len).ok()?.min(max);
            let n_java = sys::jsize::try_from(n).ok()?;
            let mut units = Units(vec![0; n]);
            (jni.v1_2.GetStringRegion)(env, s, 0, n_java, units.0.as_mut_ptr());
            if (jni.v1_2.ExceptionCheck)(env) != JNI_FALSE {
                (jni.v1_1.ExceptionClear)(env);
                return None;
            }
            Some(units)
        }
    }

    /// A payload array's bytes, copied into a `Vec` of exactly its length (allocated once, so
    /// no regrowth leaves an unwiped copy), or `None` for null. The bridge owns the `Vec` from
    /// then on and wipes it for a sensitive channel. An array over [`MAX_JNI_PAYLOAD`] is
    /// refused (`TooLarge`) before anything is copied; a Java exception is cleared
    /// (`BadMessage`).
    ///
    /// # Safety
    /// `env` is this call's JNIEnv, with no exception pending, and `array` is null or a live
    /// `byte[]` reference.
    unsafe fn read_payload(
        env: *mut sys::JNIEnv,
        array: sys::jbyteArray,
    ) -> Result<Option<Vec<u8>>, PluginError> {
        if array.is_null() {
            return Ok(None);
        }
        // SAFETY: caller contract: `env` points at the VM's function table, which outlives the
        // call, and `array` is a live `byte[]`. `GetByteArrayRegion` writes exactly `len`
        // bytes, the buffer's length; `jbyte` (`i8`) and `u8` have one layout.
        unsafe {
            let jni = &**env;
            let len = (jni.v1_1.GetArrayLength)(env, array);
            let n = usize::try_from(len).map_err(|_| PluginError::BadMessage)?;
            if n > MAX_JNI_PAYLOAD {
                return Err(PluginError::TooLarge);
            }
            let mut bytes = vec![0u8; n];
            (jni.v1_1.GetByteArrayRegion)(env, array, 0, len, bytes.as_mut_ptr().cast());
            if (jni.v1_2.ExceptionCheck)(env) != JNI_FALSE {
                (jni.v1_1.ExceptionClear)(env);
                bytes.zeroize();
                return Err(PluginError::BadMessage);
            }
            Ok(Some(bytes))
        }
    }

    /// `bytes` as a new `byte[]`. Null when Java could not make it (out of memory; its
    /// exception is cleared).
    ///
    /// # Safety
    /// `env` is this call's JNIEnv, with no exception pending.
    unsafe fn java_bytes(env: *mut sys::JNIEnv, bytes: &[u8]) -> sys::jbyteArray {
        let Ok(len) = sys::jsize::try_from(bytes.len()) else {
            return ptr::null_mut();
        };
        // SAFETY: caller contract; `SetByteArrayRegion` copies `len` bytes, the slice's length,
        // into the new array of that length; `u8` and `jbyte` have one layout.
        unsafe {
            let jni = &**env;
            let array = (jni.v1_1.NewByteArray)(env, len);
            if (jni.v1_2.ExceptionCheck)(env) != JNI_FALSE {
                (jni.v1_1.ExceptionClear)(env);
                return ptr::null_mut();
            }
            if array.is_null() {
                return ptr::null_mut();
            }
            (jni.v1_1.SetByteArrayRegion)(env, array, 0, len, bytes.as_ptr().cast());
            if (jni.v1_2.ExceptionCheck)(env) != JNI_FALSE {
                (jni.v1_1.ExceptionClear)(env);
                (jni.v1_1.DeleteLocalRef)(env, array);
                return ptr::null_mut();
            }
            array
        }
    }

    /// Main thread. A plugin handle for the functions below, or 0 for a bad host or when
    /// `plugin_handles::MAX_PLUGIN_BRIDGES` handles are held (logged as
    /// `render_error=TooManyPluginBridges`). Each handle is a number that holds one reference to
    /// the host's plugin queue until `nativePluginRelease`. The handle stays valid after
    /// `nativeDestroy` (the queue is closed then), until it is released. A zero, unknown or
    /// released handle is refused by every plugin entry.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePluginBridge<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) -> jlong {
        guarded("nativePluginBridge", 0, || {
            let Some(mut held) = app(host) else {
                return 0;
            };
            let app = &mut *held;
            let native = app.host.plugin_native();
            PLUGIN_BRIDGES.register(native).unwrap_or_else(|| {
                logcat::error("render_error=TooManyPluginBridges");
                0
            })
        })
    }

    /// Pump thread (one thread, which never holds a lock the main thread needs). Blocks until
    /// Rust queues a message for Kotlin and returns it encoded (`framebind_host::plugin_native::encode`), or the
    /// one-byte wake `[4]` for `ui_channel` values; null once the queue is closed
    /// (`nativePluginClose`, or the host destroyed), and from then on. Never touches the host.
    ///
    /// A released `bridge` makes a later call return null at once; a release during the wait
    /// leaves this call its reference until it returns. The bytes of a
    /// sensitive call are wiped here once copied into the returned array, which Kotlin
    /// zero-fills after handing it on. A panic closes the queue, so null always means closed.
    ///
    /// When Rust cannot hand a message over (Java cannot make the array: out of memory), a
    /// call is answered `HostGone` and the wait goes on; Kotlin's pump posts one
    /// `nativePluginDeliver` every time this returns, which delivers that answer. A listen or
    /// unlisten lost that way leaves the native side out of step on that channel until the
    /// next one. A lost wake is not owed again (it would spin while the VM stays out of
    /// memory): its `ui_channel` values wait for the next frame or delivery.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePluginWait<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        bridge: jlong,
    ) -> sys::jbyteArray {
        let raw = env.as_raw();
        // The lookup and the clone it returns live inside the catch: when the handle was
        // released during the wait, this clone is the last reference, and its drop runs the
        // queue's own drop, which must not unwind into Java.
        guarded("nativePluginWait", ptr::null_mut(), || {
            let Some(native) = PLUGIN_BRIDGES.lookup(bridge) else {
                return ptr::null_mut();
            };
            // SAFETY: `raw` is this call's env, on this thread, and nothing before this point
            // called into Java, so no exception is pending.
            unsafe { wait_for_message(raw, &native) }
        })
    }

    /// `nativePluginWait`'s body for one looked-up queue: the next message as a `byte[]`, or
    /// null once the queue is closed. A panic in the wait closes the queue.
    ///
    /// # Safety
    /// `raw` is the calling thread's `JNIEnv` for the current `nativePluginWait` call, used
    /// within that call only, with no Java exception pending.
    unsafe fn wait_for_message(raw: *mut sys::JNIEnv, native: &QueueNative) -> sys::jbyteArray {
        let next = guarded("nativePluginWait", None, || {
            Some(loop {
                // Wiped when it drops, a panic included: a sensitive call's bytes hold its
                // payload.
                let Some(bytes) = native.wait() else {
                    break ptr::null_mut();
                };
                // SAFETY: `raw` is this call's env (this function's contract); no exception is
                // pending (`java_bytes` clears its own).
                let array = unsafe { java_bytes(raw, &bytes) };
                if !array.is_null() {
                    break array;
                }
                // Lost here, the call would wait for ever: it fails instead. Kotlin posts a
                // delivery whenever this returns, which delivers that answer.
                if let Some(id) = call_id(&bytes) {
                    native.bridge().reply(id, Err(PluginError::HostGone));
                }
            })
        });
        next.unwrap_or_else(|| {
            // Kotlin's pump stops on null: the queue closes, so pending calls fail rather
            // than wait for a pump that is gone.
            guarded("nativePluginWait", (), || native.close());
            ptr::null_mut()
        })
    }

    /// Any thread. The reply to call `id` (`framebind_host::plugin_native::REPLY_*` `status`; `code` and
    /// `message` for a plugin error, `payload` for success). True when the main thread must
    /// call `nativePluginDeliver`. Never touches the host.
    ///
    /// A zero, unknown or released `bridge` returns false. The payload is copied into Rust,
    /// which wipes its copy for a sensitive channel; Kotlin zero-fills its array afterwards.
    /// A payload over 64 MiB fails the call with `TooLarge` (the bridge applies the channel's
    /// own limit too); one that cannot be read fails it with `BadMessage`. A failure's payload
    /// is never read, and the message only for a plugin error (cut to 256 chars).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePluginReply<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        bridge: jlong,
        id: jlong,
        status: jint,
        code: jint,
        message: JString<'caller>,
        payload: JByteArray<'caller>,
    ) -> jboolean {
        guarded("nativePluginReply", JNI_FALSE, || {
            let Some(native) = PLUGIN_BRIDGES.lookup(bridge) else {
                return JNI_FALSE;
            };
            // Call ids are `u64`s, which Kotlin carries in a `Long` bit for bit. The bridge
            // drops an id it does not know.
            let id = id.cast_unsigned();
            let raw = env.as_raw();
            let result = match status {
                REPLY_OK => {
                    // SAFETY: this call's env, with no exception pending, and the array
                    // Kotlin passed.
                    match unsafe { read_payload(raw, payload.as_raw()) } {
                        Ok(payload) => {
                            // Wiped if dropped by a panic before the bridge has it.
                            let mut payload = payload.map(Zeroizing::new);
                            reply_result(
                                status,
                                code,
                                None,
                                payload.as_mut().map(|p| std::mem::take(&mut **p)),
                            )
                        }
                        Err(error) => Err(error),
                    }
                }
                REPLY_PLUGIN_ERROR => {
                    // SAFETY: this call's env, with no exception pending, and the string
                    // Kotlin passed.
                    let message =
                        unsafe { read_utf16_head(raw, message.as_raw(), MAX_MESSAGE_UNITS) }
                            .map(|units| String::from_utf16_lossy(&units.0));
                    reply_result(status, code, message, None)
                }
                _ => reply_result(status, code, None, None),
            };
            to_jboolean(native.bridge().reply(id, result))
        })
    }

    /// Any thread. Event `event` on `channel` with `payload`. True when the main thread must
    /// call `nativePluginDeliver`; false when it was dropped (nobody listens, over the
    /// channel's limit, or a bad value). Never touches the host.
    ///
    /// A zero, unknown or released `bridge` returns false. The payload is copied into Rust,
    /// which wipes its copy for a sensitive channel; Kotlin zero-fills its array afterwards.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePluginEvent<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        bridge: jlong,
        channel: JString<'caller>,
        event: jint,
        payload: JByteArray<'caller>,
    ) -> jboolean {
        guarded("nativePluginEvent", JNI_FALSE, || {
            let Some(native) = PLUGIN_BRIDGES.lookup(bridge) else {
                return JNI_FALSE;
            };
            let raw = env.as_raw();
            // SAFETY: this call's env, with no exception pending, and the string Kotlin
            // passed.
            let Some(units) = (unsafe { read_utf16(raw, channel.as_raw()) }) else {
                return JNI_FALSE;
            };
            let Ok(channel) = String::from_utf16(&units.0) else {
                return JNI_FALSE;
            };
            // SAFETY: as above, and the array Kotlin passed.
            let Ok(Some(payload)) = (unsafe { read_payload(raw, payload.as_raw()) }) else {
                return JNI_FALSE;
            };
            // Wiped if dropped by a panic before the bridge has it.
            let mut payload = Zeroizing::new(payload);
            // Event numbers are `u32`s, which Kotlin carries in an `Int` bit for bit.
            let event = event.cast_unsigned();
            to_jboolean(
                native
                    .bridge()
                    .event(&channel, event, std::mem::take(&mut *payload)),
            )
        })
    }

    /// Main thread. Runs the plugin replies and events, then the values sent through
    /// `ui_channel`, waiting for the UI thread (see `Host::deliver_plugin`). True when a frame
    /// is wanted. Kotlin posts it when `nativePluginReply` or `nativePluginEvent` returns true,
    /// and once every time `nativePluginWait` returns (the wake, or an answer Rust gave for a
    /// message it could not hand over), and, while there is no surface (so no frame runs plugin
    /// work), once after a call into the app.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePluginDeliver<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) -> jboolean {
        guarded("nativePluginDeliver", JNI_FALSE, || {
            to_jboolean(
                app(host)
                    .as_deref_mut()
                    .is_some_and(|app| app.host.deliver_plugin()),
            )
        })
    }

    /// Main thread. Closes the plugin queue: the pump wakes (`nativePluginWait` returns null),
    /// what is queued is dropped (wiped), pending calls fail with `HostGone`, and later
    /// replies and events are dropped. Idempotent. Never touches the host. A zero, unknown or
    /// released `bridge` does nothing.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePluginClose<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        bridge: jlong,
    ) {
        guarded("nativePluginClose", (), || {
            if let Some(native) = PLUGIN_BRIDGES.lookup(bridge) {
                native.close();
            }
        });
    }

    /// Frees a plugin handle: its entry leaves `PLUGIN_BRIDGES`, and the queue goes once no
    /// running call holds it. Kotlin calls it once per handle, after the pump thread has ended
    /// (its `nativePluginWait` returned null), and zeroes its copy. A zero, unknown or released
    /// handle frees nothing, so a second release is harmless.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePluginRelease<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        bridge: jlong,
    ) {
        guarded("nativePluginRelease", (), || {
            // A zero, unknown or released handle frees nothing.
            PLUGIN_BRIDGES.release(bridge);
        });
    }
}
