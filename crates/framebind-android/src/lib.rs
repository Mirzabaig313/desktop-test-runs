//! The Android host of Framebind: the JNI entry points of `dev.framebind.host.RustBridge` and the
//! UI-thread host behind them. The platform-free core and the render thread are in
//! `framebind-host`.
//!
//! An app is a `cdylib` crate that links this library and declares its root view with [`app!`]. The
//! app's `HostActivity` loads that library, which exports the entry points.
//!
//! Every entry point catches panics, so no unwind crosses JNI. All run on the UI thread except
//! `nativePluginWait` (Kotlin's pump thread), `nativePluginReply` and `nativePluginEvent` (any
//! thread), which work on the plugin queue and never touch the host.
//!
//! Typed text, clips and plugin strings cross JNI as UTF-16. Every copy that may hold typed text or
//! a clip is wiped after use.

// On Android `thread_local!` expands to the OS-key implementation, which this lint misreads even
// for `const { .. }` initialisers.
#![cfg_attr(
    target_os = "android",
    allow(
        clippy::missing_const_for_thread_local,
        reason = "false positive on Android; the host's clippy still checks it"
    )
)]
// Off Android nothing calls the JNI exports, so parts of these modules are reached by tests only.
#[cfg_attr(
    not(target_os = "android"),
    expect(dead_code, reason = "reached only by the Android-only JNI exports")
)]
mod accessibility;
mod app_macro;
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
// The tests read every code in `ime`, so nothing is dead in a test build.
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "reached only by the Android-only NDK calls, the fuzz entries and tests"
    )
)]
mod image_decoder;
#[cfg_attr(
    all(not(target_os = "android"), not(test)),
    expect(dead_code, reason = "reached only by the Android-only JNI exports")
)]
mod ime;
#[cfg(target_os = "android")]
mod page_lock;
#[cfg(target_os = "android")]
mod panic_hook;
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
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "posted only by the Android-only JNI exports and tests"
    )
)]
mod vsync;
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(dead_code, reason = "made only by the Android-only JNI exports")
)]
mod vulkan_surface;

#[cfg(target_os = "android")]
pub use boot_time::boot_time;
/// The screens Framebind's own lab opens an app on, with the feature `lab` only. They are
/// [outside the version promise](framebind_host#what-is-promised).
#[cfg(feature = "lab")]
pub use framebind_host::LabScreen;
pub use framebind_host::{AppConfig, CaptureHiding, ZeroOnFree, ZeroOnFreeChoice};
/// What an app asks of the renderer, passed with [`AppConfig::with_renderer`].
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
    #[cfg(feature = "lab")]
    use framebind_host::lab_property::LAB_PROPERTY;
    use framebind_host::plugin_native::{
        MAX_ERROR_MESSAGE_CHARS, MAX_JNI_PAYLOAD, QueueNative, REPLY_OK, REPLY_PLUGIN_ERROR,
        call_id, reply_result,
    };
    use framebind_host::statistics::{MAX_PROP_VALUE_BYTES, frame_stats_logged};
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
        /// The app's config, defined by [`app!`](crate::app) in the app's `cdylib`.
        fn __framebind_android_app() -> crate::AppConfig;
    }

    unsafe extern "C" {
        /// Copies the value of `name` and its NUL into `value` and returns the length, 0 when
        /// unset. `value` holds at least [`MAX_PROP_VALUE_BYTES`] bytes.
        fn __system_property_get(
            name: *const std::ffi::c_char,
            value: *mut std::ffi::c_char,
        ) -> std::ffi::c_int;
    }

    /// A system property's raw value and its length, 0 when unset.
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

    /// Whether to log the `frames=` line: in a debug build, or when `FRAME_STATS_PROPERTY` is `1`.
    fn frame_stats_switch() -> bool {
        let (value, len) = read_property(FRAME_STATS_PROPERTY);
        frame_stats_logged(cfg!(debug_assertions), &value[..len])
    }

    /// Applies the lab property to `config`. The property is not even read for an app that does not
    /// allow it.
    #[cfg(feature = "lab")]
    fn config_with_lab_property(config: crate::AppConfig, info: &dyn Fn(&str)) -> crate::AppConfig {
        if !config.renderer().allows_lab_override() {
            return config;
        }
        let (value, len) = read_property(LAB_PROPERTY);
        config.apply_lab_property(&value[..len], info)
    }

    /// What the `Long` that `nativeCreate` returns stands for.
    struct App {
        host: Host,
        /// Released only after the backend that renders into it has been dropped.
        surface: SurfaceSlot<Window>,
        /// Started by `nativeVsyncStart`, on API 33 and later.
        vsync: Option<Arc<choreographer::Vsync>>,
        /// Declared after `host`, so it drops later: the app closes its image pool first, then this
        /// waits for the reads still running and deletes the reference to the Java `AssetManager`.
        assets: Option<assets::HeldAssets>,
    }

    impl Drop for App {
        fn drop(&mut self) {
            // First, so that a callback still posted does nothing from here on.
            if let Some(vsync) = self.vsync.take() {
                vsync.shut_down();
            }
            self.surface.release(self.host.core_mut());
            self.host.core_mut().app_mut().set_asset_reader(None);
        }
    }

    /// A counted reference to a native window.
    struct Window(NativeWindow);

    impl SurfaceWindow for Window {
        /// Compares the `ANativeWindow`, not the Java `Surface`: a surface replaced while valid
        /// keeps its Java object. Our reference keeps the old address from being reused.
        fn same_window(&self, other: &Self) -> bool {
            self.0.ptr() == other.0.ptr()
        }
    }

    /// A reference to the native window of `surface`, or `None` for a null `surface`.
    fn native_window(env: &EnvUnowned<'_>, surface: &JObject<'_>) -> Option<Window> {
        // ndk takes the `JNIEnv` type of jni-sys 0.3 and jni that of 0.4. Both are the same C
        // pointer.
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

    /// A Vulkan backend that draws into `window`. Logs the Vulkan version, or the error. While the
    /// frame statistics are on, the line also names the GPU.
    fn vulkan_backend(
        window: &Window,
        size: Size,
        config: &RendererConfig,
    ) -> Result<Box<dyn RenderBackend>, RenderError> {
        // SAFETY: `AndroidSurface::new` needs a window that outlives the backend. The `SurfaceSlot`
        // keeps `window` until the backend is dropped, and this surface makes only that one.
        // `ptr()` is a `NonNull`.
        let surface = unsafe { AndroidSurface::new(window.0.ptr().cast()) };
        // SAFETY: as above, the window stays alive until the backend is dropped.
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

    /// Runs `body`. A panic becomes `fallback` and a log line with the entry's name, never the
    /// panic's message. [`drop_panic_payload`] keeps a payload whose own `Drop` panics from
    /// unwinding into Java.
    fn guarded<T>(entry: &str, fallback: T, body: impl FnOnce() -> T) -> T {
        catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|payload| {
            drop_panic_payload(payload);
            logcat::error(&format!("panic={entry}"));
            fallback
        })
    }

    /// The handle Kotlin keeps for `app`, or 0 when `handles::MAX_LIVE_HOSTS` hosts are live.
    fn hand_out(app: App) -> jlong {
        let raw = Box::into_raw(Box::new(app));
        // SAFETY: `raw` comes from `Box::into_raw` just above. Only `nativeDestroy` frees it, after
        // `handles::release` returns it, so it is live while the table hands it out. This function
        // keeps no copy.
        if let Some(handle) = unsafe { handles::register(raw.cast()) } {
            return handle;
        }
        logcat::error("render_error=TooManyHosts");
        // SAFETY: `raw` came from `Box::into_raw` and the table refused it, so nothing else holds
        // it.
        drop(unsafe { Box::from_raw(raw) });
        0
    }

    /// The host that `handle` names. `None` for 0, a destroyed host, a handle used on another
    /// thread, and a host that an outer entry already holds. The host cannot be freed while the
    /// guard lives, so an entry must drop the guard before it returns.
    fn app(handle: jlong) -> Option<AppRef> {
        handles::lookup(handle).map(AppRef)
    }

    /// One entry's exclusive hold on its host.
    struct AppRef(handles::InUse);

    impl std::ops::Deref for AppRef {
        type Target = App;

        fn deref(&self) -> &App {
            // SAFETY: `hand_out` registers only addresses from `Box::into_raw` of an `App`. While
            // this `InUse` lives, `release` refuses the host, so nothing frees it, and `lookup`
            // gives out no second guard, so no `&mut` to it exists elsewhere.
            unsafe { &*self.0.host().cast::<App>() }
        }
    }

    impl std::ops::DerefMut for AppRef {
        fn deref_mut(&mut self) -> &mut App {
            // SAFETY: as in `deref`. This guard is the only one, so this is the only reference.
            unsafe { &mut *self.0.host().cast::<App>() }
        }
    }

    fn size(width: jint, height: jint) -> Size {
        Size {
            w: u32::try_from(width).unwrap_or(0),
            h: u32::try_from(height).unwrap_or(0),
        }
    }

    /// Starts the app and returns its host's handle, or 0 when it cannot start.
    ///
    /// The fonts come from `/system/etc/fonts.xml`. Fallback files are read on a worker thread, as
    /// an emoji or CJK font can be tens of megabytes; until one arrives its text shows as
    /// `.notdef`. `font_path` is the font Kotlin picked, used alone when `fonts.xml` is unusable.
    ///
    /// `info` holds the slots of `HostValues.kt`. A value that fails its check is left out and
    /// logged by its slot or part.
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
            // First, so that a panic below logs its location and not its message.
            crate::panic_hook::install();
            // Before the app is built, so every secret buffer it makes is locked.
            crate::page_lock::install();
            let found = env
                .with_env_no_catch(|env| -> jni::errors::Result<_> {
                    // These two leave no Java exception pending for the read of the path.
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
            // Nothing to notify: the host polls on every frame while an answer is owed.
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
                    start_app(fonts, values, os_level)
                }
                Err(e) => {
                    logcat::error(&format!("font_error={e:?}"));
                    0
                }
            }
        })
    }

    /// Builds the app and hands out its host, or returns 0 when it could not start.
    fn start_app(fonts: FontCollection, values: HostValues, os_level: jint) -> jlong {
        let log: crate::host::Log = Arc::new(logcat::info);
        let errors: crate::host::Log = Arc::new(logcat::error);
        // A panic here is logged as `render_error=AppInit`. A config that does not come from `app!`
        // is refused with a line of its own.
        let started = init_guarded(&errors, || {
            // SAFETY: `app!` defines this symbol with exactly this signature, and an app that
            // writes the definition by hand takes on the same duty. One rustc builds both crates
            // into one library, so the types and the Rust ABI agree. Without a definition the
            // library does not link or load.
            let config = unsafe { __framebind_android_app() };
            check_zero_on_free(config, &logcat::info).map(|config| {
                #[cfg(feature = "lab")]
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
        host.set_os_level(os_level);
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

    /// `surfaceCreated`: draws into `surface` from now on. False when there is no window or Vulkan
    /// failed.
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

    /// `surfaceChanged`: resizes the window, or starts drawing into a new one. A surface that the
    /// system replaced while valid arrives only here. Returns what `nativeSurfaceCreated` does.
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

    /// The number of the last frame handed to the renderer.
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

    /// The number of the newest frame presented. `Long.MAX_VALUE` when no frame will come, so that
    /// Kotlin does not wait. Never blocks.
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

    /// Whether the page under the system bars is dark.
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

    /// `onTrimMemory(level)`. True when a frame is wanted.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeTrimMemory<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        level: jint,
    ) -> jboolean {
        guarded("nativeTrimMemory", JNI_FALSE, || {
            to_jboolean(
                app(host)
                    .as_deref_mut()
                    .is_some_and(|app| app.host.trim_memory(level)),
            )
        })
    }

    /// The next timer deadline in ns on the frame clock, or -1 for none. A past time means "now".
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
            let sample = PointerSample::new(action, pointer_id, tool_type, x, y, event_time_nanos)
                .with_flags(flags);
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.touch(sample))
        })
    }

    /// One back event, `kind` being a `HostActivity.BACK_*` constant. False leaves it to the
    /// platform.
    ///
    /// A panic returns false on purpose: the platform then finishes the activity. Claiming the back
    /// could trap the user on a screen that can no longer pop.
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
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.back(kind, fraction, edge))
        })
    }

    /// Whether the app would handle a back now. Kotlin registers its back callback only then.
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
            app(host)
                .as_deref_mut()
                .is_some_and(|app| app.host.insets(left, top, right, bottom))
        })
    }

    fn to_jboolean(b: bool) -> jboolean {
        if b { JNI_TRUE } else { JNI_FALSE }
    }

    /// UTF-16 units from Java, wiped on drop as they may be a password.
    struct Units(Vec<u16>);

    impl Drop for Units {
        fn drop(&mut self) {
            self.0.zeroize();
        }
    }

    /// Clears a pending Java exception. True when there was one.
    ///
    /// # Safety
    /// `env` is this call's JNIEnv.
    unsafe fn clear_exception(env: *mut sys::JNIEnv) -> bool {
        // SAFETY: `env` is valid (caller), and both functions may be called with an exception
        // pending.
        unsafe {
            let jni = &**env;
            let pending = (jni.v1_2.ExceptionCheck)(env) != JNI_FALSE;
            if pending {
                (jni.v1_1.ExceptionClear)(env);
            }
            pending
        }
    }

    /// The UTF-16 units of `s`. The `jni` crate reads strings only as modified UTF-8. `None` for a
    /// null string, for one longer than [`MAX_TEXT_UNITS`], and after a Java exception, which is
    /// cleared.
    ///
    /// # Safety
    /// `env` is this call's JNIEnv with no exception pending, and `s` is null or a live
    /// `java.lang.String` reference.
    unsafe fn read_utf16(env: *mut sys::JNIEnv, s: jstring) -> Option<Units> {
        if s.is_null() {
            return None;
        }
        // SAFETY: `env` points at the VM's function table, which outlives the call, and `s` is a
        // live string (caller). `GetStringRegion` writes exactly `len` units, the buffer's length.
        unsafe {
            let jni = &**env;
            let len = (jni.v1_1.GetStringLength)(env, s);
            let n = usize::try_from(len).ok().filter(|&n| n <= MAX_TEXT_UNITS)?;
            let mut units = Units(vec![0; n]);
            (jni.v1_2.GetStringRegion)(env, s, 0, len, units.0.as_mut_ptr());
            if clear_exception(env) {
                return None;
            }
            Some(units)
        }
    }

    /// `s` as a new `java.lang.String`, or null when Java could not make it (the exception is
    /// cleared).
    ///
    /// # Safety
    /// `env` is this call's JNIEnv with no exception pending.
    unsafe fn java_string(env: *mut sys::JNIEnv, s: &str) -> jstring {
        // Allocated once at its final size: a regrowth would leave an unwiped copy.
        let mut units = Units(Vec::with_capacity(s.encode_utf16().count()));
        units.0.extend(s.encode_utf16());
        let Ok(len) = sys::jsize::try_from(units.0.len()) else {
            return ptr::null_mut();
        };
        // SAFETY: `env` is valid (caller), and `NewString` copies `len` units from the buffer.
        unsafe {
            let jni = &**env;
            let string = (jni.v1_1.NewString)(env, units.0.as_ptr(), len);
            if clear_exception(env) {
                return ptr::null_mut();
            }
            string
        }
    }

    /// Runs `f` with this call's `Env`. False when it fails. Clears any Java exception.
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

    /// One keyboard call, `op` being an `ime::OP_*` code. True when a frame is wanted.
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

    /// A keyboard text query, `which` being an `ime::TEXT_*` code. Null without a focused field.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeImeText<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        which: jint,
        n: jint,
    ) -> jstring {
        guarded("nativeImeText", ptr::null_mut(), || {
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

    /// Writes `[inputType, imeOptions, selStart, selEnd]` to `out`. False without a focused field.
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

    /// One key press. `unicode_char` is `getUnicodeChar(metaState)` with a dead key's
    /// `COMBINING_ACCENT` kept. `soft` marks a soft keyboard's key. Returns `ime::KEY_*` bits; a
    /// key without `KEY_HANDLED` goes on to the platform.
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

    /// The clipboard took the copy with `serial`. A cut removes its text only now. True when a
    /// field changed.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeCopied<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        serial: jlong,
    ) -> jboolean {
        guarded("nativeCopied", JNI_FALSE, || {
            to_jboolean(
                app(host)
                    .as_deref_mut()
                    .is_some_and(|app| app.host.copied(serial)),
            )
        })
    }

    /// Takes the next platform request: `[kind, a, b, c, d]` in `out`, and as the return the text
    /// of a copy, a link or a share. The kind is `ime::REQUEST_NONE` when there is none.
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
            // Checked before a request is taken, so none is lost to a short array.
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
            // Fails only when the VM is out of memory. Dropping the request is better than handing
            // it over half written.
            if !with_env(&mut env, |env| {
                out.set_region(env, 0, &numbers).map(|()| true)
            }) {
                return ptr::null_mut();
            }
            // The request wipes its text when it drops, after this.
            match request.as_ref().and_then(|r| r.text.as_deref()) {
                // Null only when Java is out of memory. Kotlin then skips the request.
                // SAFETY: this call's env.
                Some(text) => unsafe { java_string(env.as_raw(), text) },
                None => ptr::null_mut(),
            }
        })
    }

    /// `onStart` (true) and `onStop` (false).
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

    /// Whether the battery saver is on or the device is of a low-memory class. Called before the
    /// first frame and on every change. True when a frame is wanted.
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

    /// Whether the user turned animations off (an animator duration scale of 0). Called before the
    /// first frame and on every change. True when a frame is wanted.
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

    /// [`guarded`] for the calls into AccessKit, which returns JNI failures as `Err`. Such a
    /// failure logs the entry's name and returns `fallback`. Any pending Java exception is cleared:
    /// thrown at the framework's caller, such as TalkBack's node query, it would crash the app.
    fn guarded_a11y<'caller, T>(
        env: &mut EnvUnowned<'caller>,
        entry: &str,
        fallback: T,
        body: impl FnOnce(&mut Env<'caller>) -> jni::errors::Result<T>,
    ) -> T {
        let raw = env.as_raw();
        let done = guarded(entry, None, || {
            let done = env.with_env_no_catch(body).into_outcome();
            let jni::Outcome::Ok(value) = done else {
                logcat::error(&format!("a11y_error={entry}"));
                return None;
            };
            Some(value)
        });
        // SAFETY: this call's env.
        unsafe { clear_exception(raw) };
        done.unwrap_or(fallback)
    }

    /// `AccessibilityNodeProvider.createAccessibilityNodeInfo`: a new node info, or null for a bad
    /// or unknown id. Its events wait for `nativeA11yFlush`.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeA11yNodeInfo<'caller>(
        mut env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        view: JObject<'caller>,
        virtual_id: jint,
    ) -> jobject {
        guarded_a11y(&mut env, "nativeA11yNodeInfo", ptr::null_mut(), |env| {
            if accessibility::virtual_id(virtual_id).is_none() {
                return Ok(ptr::null_mut());
            }
            let Some(mut held) = app(host) else {
                return Ok(ptr::null_mut());
            };
            let info = held.host.a11y_node_info(env, &view, virtual_id)?;
            Ok(info.into_raw())
        })
    }

    /// `AccessibilityNodeProvider.findFocus`: the node with the input focus or TalkBack's cursor,
    /// or null.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeA11yFindFocus<'caller>(
        mut env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        view: JObject<'caller>,
        focus_type: jint,
    ) -> jobject {
        guarded_a11y(&mut env, "nativeA11yFindFocus", ptr::null_mut(), |env| {
            if accessibility::focus_type(focus_type).is_none() {
                return Ok(ptr::null_mut());
            }
            let Some(mut held) = app(host) else {
                return Ok(ptr::null_mut());
            };
            let info = held.host.a11y_find_focus(env, &view, focus_type)?;
            Ok(info.into_raw())
        })
    }

    /// `AccessibilityNodeProvider.performAction`. False for a bad id, an action the node does not
    /// offer, missing arguments, and an action the app refused.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeA11yAction<'caller>(
        mut env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        virtual_id: jint,
        action: jint,
        arguments: JObject<'caller>,
    ) -> jboolean {
        guarded_a11y(&mut env, "nativeA11yAction", JNI_FALSE, |env| {
            if accessibility::virtual_id(virtual_id).is_none() {
                return Ok(JNI_FALSE);
            }
            let optimistic = accessibility::optimistic(action);
            // Read before the host is borrowed. AccessKit checks the values against its tree.
            let Some(action) = PlatformAction::from_java(env, action, &arguments)? else {
                return Ok(JNI_FALSE);
            };
            let Some(mut held) = app(host) else {
                return Ok(JNI_FALSE);
            };
            let done = held.host.a11y_action(virtual_id, optimistic, &action);
            Ok(to_jboolean(done))
        })
    }

    /// A hover event in view px. True when accessibility took it. Kotlin sends hovers only while
    /// touch exploration is on.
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
            to_jboolean(
                app(host)
                    .as_deref_mut()
                    .is_some_and(|app| app.host.a11y_hover(action, x, y)),
            )
        })
    }

    /// Raises on `view` the accessibility events queued since the last flush.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeA11yFlush<'caller>(
        mut env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
        view: JObject<'caller>,
    ) {
        guarded_a11y(&mut env, "nativeA11yFlush", (), |env| {
            // The host borrow ends here: raising an event can call back into the node provider,
            // which borrows the host again.
            let Some(events) = app(host).as_deref_mut().map(|app| app.host.a11y_events()) else {
                return Ok(());
            };
            // Stops at the first failure, as no JNI call may follow a pending exception.
            events
                .into_iter()
                .try_for_each(|events| events.raise(env, &view))
        });
    }

    /// Accessibility was turned off: drops the adapter and its copy of the screen.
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

    /// Main thread. Frees the host. Refused from a thread that does not own the host, and while an
    /// entry holds it. The host then leaks unless a later destroy succeeds, as freeing it could be
    /// a use after free.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativeDestroy<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        host: jlong,
    ) {
        guarded("nativeDestroy", (), || {
            if let Some(ptr) = handles::release(host) {
                // SAFETY: `hand_out` registered `ptr` from `Box::into_raw`. `release` just removed
                // it from the table, so this is its only free, and it refuses a host that an entry
                // holds, so no reference is live.
                drop(unsafe { Box::from_raw(ptr.cast::<App>()) });
            } else if host != 0 {
                logcat::error(if handles::is_in_use(host) {
                    "render_error=DestroyInUse"
                } else {
                    "render_error=DestroyWrongThread"
                });
            }
        });
    }

    // The plugin channel. A bridge handle keeps its queue alive after `nativeDestroy`, as Kotlin's
    // threads may still use it. A zero, unknown or released handle is refused by every function
    // below.

    /// Enough for [`MAX_ERROR_MESSAGE_CHARS`] chars of two UTF-16 units each.
    const MAX_MESSAGE_UNITS: usize = 2 * MAX_ERROR_MESSAGE_CHARS;

    static PLUGIN_BRIDGES: BridgeHandles<QueueNative> = BridgeHandles::new();

    /// At most the first `max` UTF-16 units of `s`. `None` for a null string or a Java exception,
    /// which is cleared.
    ///
    /// # Safety
    /// As for [`read_utf16`].
    unsafe fn read_utf16_head(env: *mut sys::JNIEnv, s: jstring, max: usize) -> Option<Units> {
        if s.is_null() {
            return None;
        }
        // SAFETY: as in `read_utf16`. `GetStringRegion` writes exactly `n` units, the buffer's
        // length, and `n` is at most the string's length.
        unsafe {
            let jni = &**env;
            let len = (jni.v1_1.GetStringLength)(env, s);
            let n = usize::try_from(len).ok()?.min(max);
            let n_java = sys::jsize::try_from(n).ok()?;
            let mut units = Units(vec![0; n]);
            (jni.v1_2.GetStringRegion)(env, s, 0, n_java, units.0.as_mut_ptr());
            if clear_exception(env) {
                return None;
            }
            Some(units)
        }
    }

    /// A copy of a payload array, or `None` for null. Refuses more than [`MAX_JNI_PAYLOAD`] bytes
    /// before it copies any. Allocated once at its length, so no regrowth leaves an unwiped copy.
    ///
    /// # Safety
    /// `env` is this call's JNIEnv with no exception pending, and `array` is null or a live
    /// `byte[]` reference.
    unsafe fn read_payload(
        env: *mut sys::JNIEnv,
        array: sys::jbyteArray,
    ) -> Result<Option<Vec<u8>>, PluginError> {
        if array.is_null() {
            return Ok(None);
        }
        // SAFETY: `env` points at the VM's function table, which outlives the call, and `array` is
        // a live `byte[]` (caller). `GetByteArrayRegion` writes exactly `len` bytes, the buffer's
        // length. `jbyte` and `u8` have the same layout.
        unsafe {
            let jni = &**env;
            let len = (jni.v1_1.GetArrayLength)(env, array);
            let n = usize::try_from(len).map_err(|_| PluginError::BadMessage)?;
            if n > MAX_JNI_PAYLOAD {
                return Err(PluginError::TooLarge);
            }
            let mut bytes = vec![0u8; n];
            (jni.v1_1.GetByteArrayRegion)(env, array, 0, len, bytes.as_mut_ptr().cast());
            if clear_exception(env) {
                bytes.zeroize();
                return Err(PluginError::BadMessage);
            }
            Ok(Some(bytes))
        }
    }

    /// `bytes` as a new `byte[]`, or null when Java is out of memory (the exception is cleared).
    ///
    /// # Safety
    /// `env` is this call's JNIEnv with no exception pending.
    unsafe fn java_bytes(env: *mut sys::JNIEnv, bytes: &[u8]) -> sys::jbyteArray {
        let Ok(len) = sys::jsize::try_from(bytes.len()) else {
            return ptr::null_mut();
        };
        // SAFETY: `env` is valid (caller). `SetByteArrayRegion` copies `len` bytes, the slice's
        // length, into an array of that length. `u8` and `jbyte` have the same layout.
        unsafe {
            let jni = &**env;
            let array = (jni.v1_1.NewByteArray)(env, len);
            if clear_exception(env) {
                return ptr::null_mut();
            }
            if array.is_null() {
                return ptr::null_mut();
            }
            (jni.v1_1.SetByteArrayRegion)(env, array, 0, len, bytes.as_ptr().cast());
            if clear_exception(env) {
                (jni.v1_1.DeleteLocalRef)(env, array);
                return ptr::null_mut();
            }
            array
        }
    }

    /// Main thread. A new handle to the host's plugin queue, or 0 for a bad host or when
    /// `plugin_handles::MAX_PLUGIN_BRIDGES` are held. Valid until `nativePluginRelease`, also after
    /// `nativeDestroy`.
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

    /// Pump thread. Blocks until there is a message for Kotlin and returns it encoded
    /// (`framebind_host::plugin_native::encode`), or the one-byte wake `[4]` for `ui_channel`
    /// values. After `nativePluginClose` it returns the calls that still waited, then null. Null
    /// always means closed, also after a panic.
    ///
    /// When Java is out of memory and cannot take a message, a call is answered `HostGone`. A lost
    /// listen or unlisten leaves the native side out of step until the next one. A lost wake is not
    /// repeated, as that would spin; its values wait for the next frame or delivery.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePluginWait<'caller>(
        env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        bridge: jlong,
    ) -> sys::jbyteArray {
        let raw = env.as_raw();
        // Looked up inside the catch: if the handle was released during the wait, this clone is the
        // last reference, and the queue's drop must not unwind into Java.
        guarded("nativePluginWait", ptr::null_mut(), || {
            let Some(native) = PLUGIN_BRIDGES.lookup(bridge) else {
                return ptr::null_mut();
            };
            // SAFETY: `raw` is this call's env, on this thread, and nothing before this point
            // called into Java, so no exception is pending.
            unsafe { wait_for_message(raw, &native) }
        })
    }

    /// The next message as a `byte[]`, or null once the queue is closed. A panic closes the queue.
    ///
    /// # Safety
    /// `raw` is the calling thread's `JNIEnv` for the current call, with no exception pending.
    unsafe fn wait_for_message(raw: *mut sys::JNIEnv, native: &QueueNative) -> sys::jbyteArray {
        let next = guarded("nativePluginWait", None, || {
            Some(loop {
                // Wiped on drop, as a sensitive call's bytes hold its payload.
                let Some(bytes) = native.wait() else {
                    break ptr::null_mut();
                };
                // SAFETY: `raw` is this call's env (caller). `java_bytes` clears its own
                // exceptions, so none is pending.
                let array = unsafe { java_bytes(raw, &bytes) };
                if !array.is_null() {
                    break array;
                }
                // The call would otherwise wait for ever. Kotlin posts a delivery whenever this
                // function returns, which delivers the answer.
                if let Some(id) = call_id(&bytes) {
                    native.bridge().reply(id, Err(PluginError::HostGone));
                }
            })
        });
        next.unwrap_or_else(|| {
            // Kotlin's pump stops on null, so pending calls must fail now.
            guarded("nativePluginWait", (), || native.discard());
            ptr::null_mut()
        })
    }

    /// Any thread. The reply to call `id`, `status` being a
    /// `framebind_host::plugin_native::REPLY_*` code. True when the main thread must call
    /// `nativePluginDeliver`.
    ///
    /// `payload` is read only for a success and `message` only for a plugin error. The Rust copy of
    /// a sensitive payload is wiped, and Kotlin zero-fills its array. A payload over
    /// [`MAX_JNI_PAYLOAD`] fails the call with `TooLarge`, one that cannot be read with
    /// `BadMessage`.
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
            // Call ids are `u64`s, which Kotlin carries in a `Long` bit for bit.
            let id = id.cast_unsigned();
            let raw = env.as_raw();
            let result = match status {
                REPLY_OK => {
                    // SAFETY: this call's env, with no exception pending, and the array
                    // Kotlin passed.
                    match unsafe { read_payload(raw, payload.as_raw()) } {
                        Ok(payload) => {
                            // Wiped if a panic drops it before the bridge has it.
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

    /// Any thread. An event on `channel`. True when the main thread must call
    /// `nativePluginDeliver`, false when the event was dropped: nobody listens, it is over the
    /// channel's limit, or a value is bad.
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
            // Wiped if a panic drops it before the bridge has it.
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

    /// Main thread. Runs the plugin replies and events that wait, then the values sent through
    /// `ui_channel`. True when a frame is wanted. Kotlin posts it when a reply or event asks for
    /// it, whenever `nativePluginWait` returns, and after a call into the app while there is no
    /// surface.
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

    /// Main thread. Closes the plugin queue without waiting. The pump takes the calls that still
    /// wait, then gets null. Pending calls fail with `HostGone`, and later replies and events are
    /// dropped.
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

    /// Releases a plugin handle. Kotlin calls it once the pump thread has ended. A second release
    /// does nothing.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_framebind_host_RustBridge_nativePluginRelease<'caller>(
        _env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        bridge: jlong,
    ) {
        guarded("nativePluginRelease", (), || {
            PLUGIN_BRIDGES.release(bridge);
        });
    }
}
