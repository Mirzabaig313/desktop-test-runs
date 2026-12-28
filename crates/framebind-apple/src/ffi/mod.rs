//! The C functions the Swift shell calls, declared in `framebind_host.h`. Each looks the handle up
//! and calls a method of [`AppleHost`], where the checks are. A panic never unwinds into Swift:
//! [`guarded`] turns it into the export's fallback value and a log line.
//!
//! All but `framebind_host_abi_version` are for the main thread, which debug builds assert. The
//! handle table is per thread, so on another thread a handle finds no host in a release build
//! either.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;

use framebind_host::app_config::check_zero_on_free;
use framebind_host::handles;
#[cfg(any(test, feature = "lab"))]
use framebind_host::host::Log;
use framebind_host::host::init::init_guarded;
#[cfg(any(test, feature = "lab"))]
use framebind_host::statistics::MAX_PROP_VALUE_BYTES;
use framebind_host::utf16::MAX_TEXT_UNITS;
use framebind_text::unwind::drop_panic_payload;

use crate::back::SwipeArgs;
#[cfg(any(test, feature = "lab"))]
use crate::codes::LAB_OFF;
use crate::codes::{CONTENT_NONE, COVER_UP, CURSOR_DEFAULT, MAX_IME_QUERY_UNITS};
use crate::fonts::{self, FontEntry};
use crate::host::{AppleHost, create_with};
use crate::ime::{WireEditorInfo, WireRect, WireRequest};
use crate::keyboard::KeyboardPlace;
#[cfg(any(test, feature = "lab"))]
use crate::lab::LabRun;
use crate::log::{self, LogFn, error_log, info_log};
use crate::scroll::ScrollArgs;
use crate::touch::TouchArgs;
use crate::{ABI_VERSION, AppConfig};

#[cfg(not(test))]
unsafe extern "C" {
    /// 1 on the main thread, 0 elsewhere.
    fn pthread_main_np() -> std::ffi::c_int;
}

unsafe extern "Rust" {
    /// The app's config, defined by `framebind_apple::app!` in the app's crate.
    ///
    /// # Safety
    /// The definition has this exact signature. `app!` writes it in the app's own crate, which one
    /// rustc builds into the same archive, so the types and the Rust ABI agree.
    fn __framebind_apple_app() -> AppConfig;
}

#[cfg(test)]
mod tests;

#[cfg(test)]
thread_local! {
    /// The next guarded call panics inside the guard.
    static PANIC_IN_GUARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A failed assert panics inside the guard. Tests run on other threads, so a test build has no
/// check.
#[cfg(not(test))]
fn assert_main_thread() {
    // SAFETY: it takes no argument and reads nothing of this process.
    let on_main = unsafe { pthread_main_np() } != 0;
    debug_assert!(on_main, "the host's functions are for the main thread only");
}

#[cfg(test)]
fn assert_main_thread() {}

/// Runs `body`. A panic gives `fallback` and logs `panic=<entry>`, never the panic's message. The
/// payload goes through [`drop_panic_payload`], since its own drop may panic too.
fn guarded<T>(entry: &'static str, fallback: T, body: impl FnOnce() -> T) -> T {
    run_guarded(entry, fallback, true, body)
}

/// [`guarded`] without the check for the main thread.
fn guarded_any_thread<T>(entry: &'static str, fallback: T, body: impl FnOnce() -> T) -> T {
    run_guarded(entry, fallback, false, body)
}

fn run_guarded<T>(
    entry: &'static str,
    fallback: T,
    main_thread_only: bool,
    body: impl FnOnce() -> T,
) -> T {
    catch_unwind(AssertUnwindSafe(|| {
        #[cfg(test)]
        if PANIC_IN_GUARD.replace(false) {
            panic!("a test's panic inside the guard");
        }
        if main_thread_only {
            assert_main_thread();
        }
        body()
    }))
    .unwrap_or_else(|payload| {
        drop_panic_payload(payload);
        log::process_error(&format!("panic={entry}"));
        fallback
    })
}

/// The handle for `host`, or 0 when this thread already holds `handles::MAX_LIVE_HOSTS` hosts.
fn hand_out(host: AppleHost) -> i64 {
    let raw = Box::into_raw(Box::new(host));
    // SAFETY: `raw` comes from `Box::into_raw` above. Once registered, only
    // `framebind_host_destroy` frees it, after `handles::release` returned it, and only the table's
    // guards reach it.
    if let Some(handle) = unsafe { handles::register(raw.cast()) } {
        return handle;
    }
    // SAFETY: `raw` comes from `Box::into_raw` above, and the table refused it, so nothing else
    // holds it.
    let host = unsafe { Box::from_raw(raw) };
    host.log_error("render_error=TooManyHosts");
    0
}

/// The only reference to a host while an export uses it.
struct HostRef(handles::InUse);

impl std::ops::Deref for HostRef {
    type Target = AppleHost;

    fn deref(&self) -> &AppleHost {
        // SAFETY: outside tests only `hand_out` registers addresses, each from `Box::into_raw` of
        // an `AppleHost`. `release` refuses a host that an `InUse` holds, so it is not freed under
        // this guard. `lookup` refuses a second guard, so there is no `&mut` to it elsewhere.
        unsafe { &*self.0.host().cast::<AppleHost>() }
    }
}

impl std::ops::DerefMut for HostRef {
    fn deref_mut(&mut self) -> &mut AppleHost {
        // SAFETY: as in `deref`. This guard is the only one, so this is the only reference to the
        // host.
        unsafe { &mut *self.0.host().cast::<AppleHost>() }
    }
}

/// The live host `handle` names. `None` also on another thread and while another export holds the
/// host.
fn host_of(handle: i64) -> Option<HostRef> {
    handles::lookup(handle).map(HostRef)
}

/// A lab value as the shell passed it.
#[cfg(any(test, feature = "lab"))]
#[derive(Clone, Copy)]
struct LabValue {
    utf8: *const u8,
    len: usize,
}

/// Holds nothing of the value.
#[cfg(any(test, feature = "lab"))]
const BAD_LAB_VALUE_LINE: &str = "lab_error=BadValue";

/// Applies the lab value to `config`. An app that does not allow the lab override does not read it.
/// A refused value logs one fixed line, and the app starts as without one.
///
/// # Safety
/// `lab`'s pointer is null or points to `len` readable bytes.
#[cfg(any(test, feature = "lab"))]
unsafe fn start_lab(
    config: AppConfig,
    lab: Option<LabValue>,
    errors: &Log,
) -> (AppConfig, Option<LabRun>) {
    let Some(lab) = lab.filter(|_| config.renderer().allows_lab_override()) else {
        return (config, None);
    };
    let value = if lab.utf8.is_null() || lab.len >= MAX_PROP_VALUE_BYTES {
        &[]
    } else {
        // SAFETY: the pointer is not null, and the caller gives `len` readable bytes for the call.
        // `len` is under the limit, so the size fits an `isize`.
        unsafe { std::slice::from_raw_parts(lab.utf8, lab.len) }
    };
    let (config, started) = config.apply_lab_start(value);
    if started.is_none() {
        errors(BAD_LAB_VALUE_LINE);
    }
    (config, started.map(|started| LabRun::new(started.screen)))
}

/// What the two create functions share. A refusal logs one fixed line and gives 0.
///
/// # Safety
/// As for `framebind_host_create`, and for `lab` as for [`start_lab`].
unsafe fn create(
    fonts: *const FontEntry,
    n: usize,
    locale: *const u8,
    locale_len: usize,
    #[cfg(any(test, feature = "lab"))] lab: Option<LabValue>,
    sink: Option<LogFn>,
) -> i64 {
    let info = info_log(sink);
    let errors = error_log(sink);
    // SAFETY: the caller's duty for `locale`.
    let Some(locale) = (unsafe { fonts::read_locale(locale, locale_len) }) else {
        errors("locale_error=BadLocale");
        return 0;
    };
    // SAFETY: the caller's duty for `fonts` and the entries.
    let read = unsafe { fonts::read_entries(fonts, n) };
    let built = read.and_then(|entries| fonts::collection(&entries, locale));
    let collected = match built {
        Ok(collected) => collected,
        Err(refusal) => {
            errors(refusal.log_line());
            return 0;
        }
    };
    // A panic in the app's closure is logged as `render_error=AppInit`.
    let Some(config) = init_guarded(&errors, || {
        // SAFETY: `app!` defines this symbol with the declaration's signature.
        unsafe { __framebind_apple_app() }
    }) else {
        return 0;
    };
    // Refuses a config that does not come from `app!`.
    let config = match check_zero_on_free(config, &*info) {
        Ok(config) => config,
        Err(refusal) => {
            errors(refusal.log_line());
            return 0;
        }
    };
    // SAFETY: the caller's duty for `lab`.
    #[cfg(any(test, feature = "lab"))]
    let (config, run) = unsafe { start_lab(config, lab, &errors) };
    create_with(config, collected, info, errors).map_or(0, |host| {
        #[cfg(any(test, feature = "lab"))]
        let host = {
            let mut host = host;
            host.set_lab(run);
            host
        };
        hand_out(host)
    })
}

/// Installs the panic hook, which prints a panic's location only, and the page lock for secret
/// buffers. Both come before the app is built. Tests install neither: the hook would hide a failing
/// test's message.
#[cfg(not(test))]
fn install_process_wide(sink: Option<LogFn>) {
    use std::sync::Once;

    static HOOK: Once = Once::new();
    log::adopt_process_sink(sink);
    framebind_host::panic_hook::install_in(&HOOK, log::panic_sink);
    crate::page_lock::install(&*info_log(sink));
}

/// The version of these functions, [`ABI_VERSION`]. Any thread may call it.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_abi_version() -> u32 {
    guarded_any_thread("framebind_host_abi_version", 0, || ABI_VERSION)
}

/// Starts a host and returns its handle, or 0 when it did not start, with a fixed line logged
/// through `log`.
///
/// # Safety
/// The call is on the main thread. `fonts` points to `n` readable entries, and each entry's `path`
/// and `postscript_name` and `locale` point to as many readable bytes as their lengths say, all for
/// the call. A pointer may be null when its length is 0.
///
/// `log` is null or a function that any thread may call for the rest of the process. The host's
/// threads and the process-wide panic hook keep it. The panic hook uses the callback of the latest
/// call that passed one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_create(
    fonts: *const FontEntry,
    n: usize,
    locale: *const u8,
    locale_len: usize,
    log: Option<LogFn>,
) -> i64 {
    guarded("framebind_host_create", 0, || {
        #[cfg(not(test))]
        install_process_wide(log);
        // SAFETY: the caller's duty.
        unsafe {
            create(
                fonts,
                n,
                locale,
                locale_len,
                #[cfg(any(test, feature = "lab"))]
                None,
                log,
            )
        }
    })
}

/// [`framebind_host_create`] with a lab value, the text of the launch argument `--lab`
/// (`open=list,report=0`). It chooses the page the app starts on and turns the frame report on or
/// off. A refused value logs `lab_error=BadValue`, and the app starts all the same. Only a build
/// with the feature `lab` exports this function and `framebind_host_lab_tick`.
///
/// # Safety
/// As for [`framebind_host_create`], and `lab` is null or points to `lab_len` readable bytes for
/// the call.
#[cfg(any(test, feature = "lab"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_create_lab(
    fonts: *const FontEntry,
    n: usize,
    locale: *const u8,
    locale_len: usize,
    lab: *const u8,
    lab_len: usize,
    log: Option<LogFn>,
) -> i64 {
    guarded("framebind_host_create_lab", 0, || {
        #[cfg(not(test))]
        install_process_wide(log);
        let value = LabValue {
            utf8: lab,
            len: lab_len,
        };
        // SAFETY: the caller's duty.
        unsafe { create(fonts, n, locale, locale_len, Some(value), log) }
    })
}

/// One tick of the shell's lab timer, at `time_ns` on the frame clock. Logs the CPU time and memory
/// of the process and its frames as numbers, and starts the next fling of a run that has one. A
/// `LAB_*` code, `LAB_OFF` for a host without a lab value.
#[cfg(any(test, feature = "lab"))]
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_lab_tick(host: i64, time_ns: i64) -> i32 {
    guarded("framebind_host_lab_tick", LAB_OFF, || {
        host_of(host)
            .as_deref_mut()
            .map_or(LAB_OFF, |host| host.lab_tick(time_ns))
    })
}

/// Stops the host and frees it. From another thread, for an unknown handle and while an export
/// holds the host, it frees nothing and logs a fixed line.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_destroy(host: i64) {
    guarded("framebind_host_destroy", (), || {
        if let Some(ptr) = handles::release(host) {
            // SAFETY: `ptr` comes from `Box::into_raw` in `hand_out`. `release` removed it from the
            // table, so this is its only free, and it refuses a host in use, so no reference is
            // live.
            let host = unsafe { Box::from_raw(ptr.cast::<AppleHost>()) };
            #[cfg(target_os = "macos")]
            let mut host = host;
            // A panic of the app's code still drops the host.
            #[cfg(target_os = "macos")]
            host.window_closes();
            drop(host);
        } else if host != 0 {
            log::process_error(if handles::is_in_use(host) {
                "render_error=DestroyInUse"
            } else {
                "render_error=DestroyWrongThread"
            });
        }
    });
}

/// Draws into `layer` from now on. False for a null layer, a size out of range, after
/// [`framebind_host_enter_background`] until the app is shown again, and when Metal does not start,
/// which is logged.
///
/// # Safety
/// `layer` is null or points to a live Objective-C object, and the call is on the thread that owns
/// it, the main thread for a layer in a view. The shell keeps its own reference to the layer until
/// `framebind_host_detach_layer` or `framebind_host_destroy` returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_attach_layer(
    host: i64,
    layer: *mut c_void,
    w_px: u32,
    h_px: u32,
) -> bool {
    guarded("framebind_host_attach_layer", false, || {
        let Some(layer) = NonNull::new(layer) else {
            return false;
        };
        let Some(mut held) = host_of(host) else {
            return false;
        };
        // SAFETY: the caller's duty.
        unsafe { held.attach_layer(layer, w_px, h_px) }
    })
}

/// The layer's new size. False without a layer or for a size out of range.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_resize(host: i64, w_px: u32, h_px: u32) -> bool {
    guarded("framebind_host_resize", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.resize(w_px, h_px))
    })
}

/// Stops drawing and lets go of the layer. Returns after the render thread dropped the backend.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_detach_layer(host: i64) {
    guarded("framebind_host_detach_layer", (), || {
        if let Some(host) = host_of(host).as_deref_mut() {
            host.detach_layer();
        }
    });
}

/// The number of the last frame handed to the renderer.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_submitted_frames(host: i64) -> u64 {
    guarded("framebind_host_submitted_frames", 0, || {
        host_of(host)
            .as_deref()
            .map_or(0, AppleHost::submitted_frames)
    })
}

/// The number of the newest frame committed with its present, displayed or not. `u64::MAX` when no
/// frame will come, so that nothing waits for one. Never blocks.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_presented_frames(host: i64) -> u64 {
    guarded("framebind_host_presented_frames", u64::MAX, || {
        host_of(host)
            .as_deref()
            .map_or(u64::MAX, AppleHost::presented_frames)
    })
}

/// Whether the page is dark, from the last frame's background.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_page_dark(host: i64) -> bool {
    guarded("framebind_host_page_dark", false, || {
        host_of(host).as_deref().is_some_and(AppleHost::page_dark)
    })
}

/// Draws one frame at `now_ns`. True when another is wanted.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_frame(host: i64, now_ns: i64) -> bool {
    guarded("framebind_host_frame", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.frame(now_ns))
    })
}

/// The shell's wake hook, `framebind_wake_fn` in the header. Called from any thread with the handle
/// it was set for, when work waits for the main thread. It posts one `framebind_host_deliver` for
/// that handle to the main queue and returns.
pub type WakeFn = extern "C" fn(host: i64);

/// Sets the host's wake hook in place of an earlier one. When a wake is already owed, `wake` is
/// called once before this returns. False for a null `wake` and an unknown handle.
///
/// # Safety
/// The call is on the main thread. `wake` is null or a function that any thread may call for the
/// rest of the process, also once after `framebind_host_destroy`. It returns promptly, never
/// unwinds and calls no `framebind_host_*` function itself.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_set_wake(host: i64, wake: Option<WakeFn>) -> bool {
    guarded("framebind_host_set_wake", false, || {
        let Some(wake) = wake else {
            return false;
        };
        let Some(mut held) = host_of(host) else {
            return false;
        };
        // The caller's duty for `wake` is what `App::set_wake` asks of a hook.
        held.set_wake(host, wake);
        true
    })
}

/// Runs what waits for the main thread: plugin replies and events, values from other threads and
/// decoded pictures. True when something ran and a frame is wanted. Without a layer it runs them
/// too and answers false, and so does a hidden app, unless it keeps its text in the background.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_deliver(host: i64) -> bool {
    guarded("framebind_host_deliver", false, || {
        host_of(host).as_deref_mut().is_some_and(AppleHost::deliver)
    })
}

/// One touch of a finger, pen or mouse. `phase` is a `TOUCH_*` code, `kind` a `POINTER_*` code, and
/// `id` a number from 0 to 31 that stays the same from began to ended. The position is in px, the
/// time in ns on the frame clock. `first` is true for a began while no other touch is down. True
/// when a frame is wanted. An unknown code, a bad `id` and a position that is not finite are
/// refused.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_touch(
    host: i64,
    phase: i32,
    id: i32,
    kind: i32,
    x_px: f32,
    y_px: f32,
    time_ns: i64,
    first: bool,
) -> bool {
    guarded("framebind_host_touch", false, || {
        let args = TouchArgs {
            phase,
            id,
            kind,
            x_px,
            y_px,
            time_ns,
            first,
        };
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.touch(args))
    })
}

/// The pointer is at (`x_px`, `y_px`) with no button down. True when a frame is wanted. A position
/// that is not finite changes nothing.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_hover(host: i64, x_px: f32, y_px: f32, time_ns: i64) -> bool {
    guarded("framebind_host_hover", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.hover(x_px, y_px, time_ns))
    })
}

/// The pointer left the window. True when a frame is wanted.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_hover_end(host: i64) -> bool {
    guarded("framebind_host_hover_end", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(AppleHost::hover_end)
    })
}

/// The cursor the element under the pointer asks for, a `CURSOR_*` code.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_cursor(host: i64) -> i32 {
    guarded("framebind_host_cursor", CURSOR_DEFAULT, || {
        host_of(host)
            .as_deref()
            .map_or(CURSOR_DEFAULT, AppleHost::cursor)
    })
}

/// A secondary click in px: the right button, two fingers on a trackpad or a Control-click. One
/// call is the whole click, made as the button goes down. A text field opens its menu there. True
/// when a frame is wanted. It does nothing while the primary button is down or a Back swipe runs.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_secondary_click(
    host: i64,
    x_px: f32,
    y_px: f32,
    time_ns: i64,
) -> bool {
    guarded("framebind_host_secondary_click", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.secondary_click(x_px, y_px, time_ns))
    })
}

/// The menu bar items that do something now, as `MENU_ENABLED_*` bits. 0 while an input method
/// composes. Allocates nothing.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_menu_enabled(host: i64) -> u32 {
    guarded("framebind_host_menu_enabled", 0, || {
        host_of(host).as_deref().map_or(0, AppleHost::menu_enabled)
    })
}

/// One wheel notch or one phase of a trackpad scroll. `phase` is a `SCROLL_*` code, the position
/// and the scroll are in px, the scroll as the content moves, and `vx` and `vy` are the release
/// velocity in px/s for an end and 0 otherwise. True when a frame is wanted.
///
/// With trackpad Back on and a page to go back to, a begin that moves to the right more than down
/// is offered to the app's scroll views first. When none takes it, the gesture is a Back swipe. An
/// unknown phase and a value that is not finite are refused.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_scroll(
    host: i64,
    phase: i32,
    x_px: f32,
    y_px: f32,
    dx_px: f32,
    dy_px: f32,
    vx: f32,
    vy: f32,
    time_ns: i64,
) -> bool {
    guarded("framebind_host_scroll", false, || {
        let args = ScrollArgs {
            phase,
            x_px,
            y_px,
            dx_px,
            dy_px,
            vx,
            vy,
            time_ns,
        };
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.scroll(args))
    })
}

/// Ends every gesture: the system took the touches away or the window lost the focus. True when a
/// frame is wanted.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_cancel_touches(host: i64, time_ns: i64) -> bool {
    guarded("framebind_host_cancel_touches", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.cancel_touches(time_ns))
    })
}

/// When the app next needs a frame for a timer or an animation, in ns on the frame clock, or -1 for
/// none.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_next_deadline_ns(host: i64) -> i64 {
    guarded("framebind_host_next_deadline_ns", -1, || {
        host_of(host)
            .as_deref()
            .map_or(-1, AppleHost::next_deadline_ns)
    })
}

/// Shows or hides the app. Hidden, it draws nothing and has no deadline. Hiding keeps the layer. An
/// iPhone hides with [`framebind_host_enter_background`].
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_foreground(host: i64, foreground: bool) {
    guarded("framebind_host_foreground", (), || {
        if let Some(host) = host_of(host).as_deref_mut() {
            host.foreground(foreground);
        }
    });
}

/// An iPhone's move to the background, where the system refuses GPU work. Draws a frame with
/// secrets masked, clears what the app showed, waits for both at most 1 s and lets go of the layer,
/// all within about 3 s. No layer is attached until [`framebind_host_foreground`] shows the app
/// again. The shell calls [`framebind_host_cover`] first.
///
/// False when the cover has to be up also for an app that opted out: the page showed a secret as it
/// left or less than about 1 s before, or the masked frame did not complete and the layer may show
/// an earlier one.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_enter_background(host: i64) -> bool {
    guarded("framebind_host_enter_background", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(AppleHost::enter_background)
    })
}

/// Tells the privacy cover what the scene did, a `COVER_EVENT_*` code, and answers `COVER_*` bits:
/// whether the cover is up and whether the shell attaches the layer again. The cover is up for an
/// unknown handle and after a panic. Allocates nothing.
///
/// `always` is false for an app that opted out. Its cover is up only in the background, over a page
/// that shows a secret or just showed one, or over a frame that was not masked. For every app the
/// cover is up while the screen is captured and the app hides all of itself then, and while a
/// secret from before a capture may still show.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_cover(host: i64, event: i32, always: bool) -> i32 {
    guarded("framebind_host_cover", COVER_UP, || {
        host_of(host)
            .as_deref_mut()
            .map_or(COVER_UP, |host| host.cover(event, always))
    })
}

/// The display scale, the font scale, the font weight adjustment and the system's dark setting.
/// False, with nothing changed, for a scale out of range.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_config(
    host: i64,
    scale: f32,
    font_scale: f32,
    weight_adjustment: i32,
    dark: bool,
) -> bool {
    guarded("framebind_host_config", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.config(scale, font_scale, weight_adjustment, dark))
    })
}

/// The window's safe area in physical px. A negative side counts as 0. True when it changed, and a
/// frame is wanted.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_insets(
    host: i64,
    left_px: i32,
    top_px: i32,
    right_px: i32,
    bottom_px: i32,
) -> bool {
    guarded("framebind_host_insets", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.insets(left_px, top_px, right_px, bottom_px))
    })
}

/// Where the soft keyboard is, in physical px down from the view's top. It counts only when it
/// reaches the screen's bottom, and what it covers of the view replaces a smaller bottom of the
/// safe area. All 0 for no keyboard. True when a frame is wanted.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_keyboard(
    host: i64,
    view_height_px: f32,
    screen_bottom_px: f32,
    keyboard_top_px: f32,
    keyboard_bottom_px: f32,
) -> bool {
    guarded("framebind_host_keyboard", false, || {
        host_of(host).as_deref_mut().is_some_and(|host| {
            host.keyboard(KeyboardPlace {
                view_height: view_height_px,
                screen_bottom: screen_bottom_px,
                top: keyboard_top_px,
                bottom: keyboard_bottom_px,
            })
        })
    })
}

/// What the shell runs on, a `DEVICE_*` code, sent once right after create. Only an iPhone build
/// told `DEVICE_IPHONE` hands sensitive copies to the shell. False for an unknown code and for
/// every call after the first one taken.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_device(host: i64, device: i32) -> bool {
    guarded("framebind_host_set_device", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_device(device))
    })
}

/// How close together the app sets its controls, a `DENSITY_*` code. True when it changed, and a
/// frame is wanted.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_density(host: i64, code: i32) -> bool {
    guarded("framebind_host_set_density", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_density(code))
    })
}

/// The system's display settings: the `DISPLAY_*` bits that are on. A missing bit turns its setting
/// off, and an unknown one refuses the call. True when one changed, and a frame is wanted.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_display(host: i64, flags: u32) -> bool {
    guarded("framebind_host_set_display", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_display(flags))
    })
}

/// Whether the window looks like the one the user works in: on the Mac, the key or main window. A
/// host starts with true. True when it changed, and a frame is wanted.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_window_active(host: i64, active: bool) -> bool {
    guarded("framebind_host_set_window_active", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_window_active(active))
    })
}

/// Whether the window has the keyboard: on the Mac, whether it is the key window. A host starts
/// with true. True when it changed, and a frame is wanted.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_window_focused(host: i64, focused: bool) -> bool {
    guarded("framebind_host_set_window_focused", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_window_focused(focused))
    })
}

/// Whether the system says that the screen is recorded, mirrored or shared. A host starts with
/// false. While it is true, no new frame shows a secret, unless the app chose to hide nothing
/// (`AppConfig::hide_in_capture`). [`framebind_host_cover`] then says whether the whole app is
/// covered. True when it changed, and after a panic in the app's code: a frame is then wanted at
/// once.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_captured(host: i64, captured: bool) -> bool {
    guarded("framebind_host_set_captured", true, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_captured(captured))
    })
}

/// The page colour of the dark or light theme, as red, green, blue and alpha from the top byte
/// down. 0 for an unknown handle.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_page_color(host: i64, dark: bool) -> u32 {
    guarded("framebind_host_page_color", 0, || {
        host_of(host)
            .as_deref()
            .map_or(0, |host| host.page_color(dark))
    })
}

/// One back event. `kind` is a `BACK_*` code, `fraction` the progress of a `BACK_PROGRESS`, and
/// `edge` an `EDGE_*` code for a start. True when the app handled it, and a frame is wanted. When
/// it is false, the back is the platform's.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_back(host: i64, kind: i32, fraction: f32, edge: i32) -> bool {
    guarded("framebind_host_back", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.back(kind, fraction, edge))
    })
}

/// Whether the app would handle a back now. The shell reads it after every call and every frame.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_can_go_back(host: i64) -> bool {
    guarded("framebind_host_can_go_back", false, || {
        host_of(host).as_deref().is_some_and(AppleHost::can_go_back)
    })
}

/// Whether a two-finger horizontal swipe that no scroll view takes goes back. Off when a host is
/// made.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_trackpad_back(host: i64, on: bool) {
    guarded("framebind_host_trackpad_back", (), || {
        if let Some(host) = host_of(host).as_deref_mut() {
            host.set_trackpad_back(on);
        }
    });
}

/// One phase of a left-edge pan. `phase` is a `SWIPE_*` code, `dx_px` the move since the last call,
/// positive to the right, and `vx_px_per_s` the release speed for an end. True when the app handled
/// the back event it made, and a frame is wanted. Without a layer only a cancel does anything.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_back_swipe(
    host: i64,
    phase: i32,
    dx_px: f32,
    vx_px_per_s: f32,
) -> bool {
    guarded("framebind_host_back_swipe", false, || {
        let args = SwipeArgs {
            phase,
            dx_px,
            vx_px_per_s,
        };
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.back_swipe(args))
    })
}

/// One hardware key press. `key` is a `KEY_*` code, `character` the Unicode scalar of a
/// `KEY_CHARACTER` and 0 otherwise, `modifiers` the `MOD_*` bits, `repeat` true for a held key's
/// repeat and `soft` true for a key the text system makes, such as a soft Backspace.
///
/// Answers `KEY_HANDLED` when the app took the key and `KEY_FRAME` when a frame is wanted. 0 for a
/// refused call and for a press the shell passes on to the system: a plain character while a field
/// has the focus, every hardware key while it composes, Command-V while the text input view holds
/// the keyboard, and the system's own shortcuts.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_key(
    host: i64,
    key: i32,
    character: u32,
    modifiers: i32,
    repeat: bool,
    soft: bool,
) -> i32 {
    guarded("framebind_host_key", 0, || {
        host_of(host)
            .as_deref_mut()
            .map_or(0, |host| host.key(key, character, modifiers, repeat, soft))
    })
}

/// `out`, when it is not null and is aligned for `T`.
fn writable<T>(out: *mut T) -> Option<NonNull<T>> {
    NonNull::new(out).filter(|pointer| pointer.as_ptr().is_aligned())
}

/// Most units of a `u16` slice, whose byte size must not exceed `isize::MAX`.
const MAX_SLICE_UNITS: usize = isize::MAX as usize / std::mem::size_of::<u16>();

/// The shell's text as a slice. With `len` 0 the pointer does not matter, since Swift's empty array
/// has no base address. `None` for a text over [`MAX_TEXT_UNITS`] and for a null or misaligned
/// pointer with a length.
///
/// # Safety
/// `units` points to `len` readable units for as long as the slice is used, when it is not null
/// and `len` is not 0.
unsafe fn read_units<'a>(units: *const u16, len: usize) -> Option<&'a [u16]> {
    if len > MAX_TEXT_UNITS {
        return None;
    }
    if len == 0 {
        return Some(&[]);
    }
    let pointer = NonNull::new(units.cast_mut()).filter(|p| p.as_ptr().is_aligned())?;
    // SAFETY: the caller gives `len` readable units at `pointer`, which is not null and is aligned.
    // `len` is at most `MAX_TEXT_UNITS`, so the byte size is far below `isize::MAX`.
    Some(unsafe { std::slice::from_raw_parts(pointer.as_ptr(), len) })
}

/// Whether the shell's text input view is first responder. Without it, a focused field gets its
/// characters from [`framebind_host_key`]. False until the first call.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_text_view(host: i64, held: bool) {
    guarded("framebind_host_text_view", (), || {
        if let Some(host) = host_of(host).as_deref_mut() {
            host.text_view(held);
        }
    });
}

/// Takes the oldest platform request into `out`: a `REQUEST_*` kind, its flags and numbers and, for
/// a copy, a link or a share, the length of the text that [`framebind_host_request_text`] gives.
/// The shell calls it after every call into the host and every frame, until it answers false. A
/// null or misaligned `out` takes nothing. Off the iPhone sensitive copies and clears are dropped
/// here.
///
/// # Safety
/// `out` is null or points to a `FramebindRequest` that is writable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_take_request(host: i64, out: *mut WireRequest) -> bool {
    guarded("framebind_host_take_request", false, || {
        let Some(out) = writable(out) else {
            return false;
        };
        let Some(request) = host_of(host)
            .as_deref_mut()
            .and_then(AppleHost::take_request)
        else {
            return false;
        };
        // SAFETY: the caller gives a writable `FramebindRequest` at `out`, which is not null and is
        // aligned. `tests/header.rs` and `ime/tests.rs` hold the two layouts equal.
        unsafe { out.as_ptr().write(request) };
        true
    })
}

/// Writes the text of the last copy, link or share request into `out` as UTF-16, wipes Rust's copy
/// and returns the units written. -1 when no text is held, for a null or misaligned `out` and when
/// `capacity` is too small, and then the text stays. It is wiped too when the next request is taken
/// and when the host is destroyed.
///
/// # Safety
/// `out` is null or points to `capacity` units that are writable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_request_text(
    host: i64,
    out: *mut u16,
    capacity: usize,
) -> i64 {
    guarded("framebind_host_request_text", -1, || {
        // Not cut to a field's limit: an app's `clipboard_copy` takes a text of any length.
        let capacity = capacity.min(MAX_SLICE_UNITS);
        let buffer: &mut [u16] = if capacity == 0 {
            &mut []
        } else {
            let Some(out) = writable(out) else {
                return -1;
            };
            // SAFETY: the caller gives `capacity` writable units at `out`, which is not null and is
            // aligned. `capacity` is at most `MAX_SLICE_UNITS`, so the byte size fits an `isize`.
            // No other reference to them exists.
            unsafe { std::slice::from_raw_parts_mut(out.as_ptr(), capacity) }
        };
        host_of(host)
            .as_deref_mut()
            .map_or(-1, |host| host.request_text(buffer))
    })
}

/// Writes what the focused field asks of the keyboard, and its selection, into `out`. False without
/// a focused field and for a null or misaligned `out`.
///
/// # Safety
/// `out` is null or points to a `FramebindEditorInfo` that is writable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_editor_info(host: i64, out: *mut WireEditorInfo) -> bool {
    guarded("framebind_host_editor_info", false, || {
        let Some(out) = writable(out) else {
            return false;
        };
        let Some(info) = host_of(host).as_deref().and_then(AppleHost::editor_info) else {
            return false;
        };
        // SAFETY: as in `framebind_host_take_request`.
        unsafe { out.as_ptr().write(info) };
        true
    })
}

/// What the focused field's text is, for `textContentType`: a `CONTENT_*` code, `CONTENT_NONE`
/// without a focused field or an autofill hint.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_content_type(host: i64) -> i32 {
    guarded("framebind_host_content_type", CONTENT_NONE, || {
        host_of(host)
            .as_deref()
            .map_or(CONTENT_NONE, AppleHost::content_type)
    })
}

/// One edit from the text system. `op` is an `EDIT_*` code, `units` the UTF-16 text of a commit or
/// a compose, null with `len` 0 for no text, and `a` and `b` the op's numbers. True when a field
/// took the edit, and a frame is wanted. Unknown codes, bad offsets and a text over 512 Ki units or
/// with a lone surrogate are refused, and nothing changes.
///
/// # Safety
/// `units` is null or points to `len` readable units for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_ime_edit(
    host: i64,
    op: i32,
    units: *const u16,
    len: usize,
    a: i64,
    b: i64,
) -> bool {
    guarded("framebind_host_ime_edit", false, || {
        // SAFETY: the caller's duty.
        let Some(text) = (unsafe { read_units(units, len) }) else {
            return false;
        };
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.ime_edit(op, Some(text), a, b))
    })
}

/// Replaces a range with one text, as one batch. `op` is `EDIT_COMMIT` or `EDIT_COMPOSE`, and the
/// caret goes after the text. `start` and `end` are the range in UTF-16 units, or -1 and -1 for the
/// composition or the selection. `select_start` and `select_end` are the part of a composed text to
/// select, counted from its start, or -1 and -1.
///
/// All of it goes to the field that has the focus when the call begins. When a step makes the app
/// move the focus, the rest is dropped. True when a frame is wanted. Refused with nothing changed
/// as [`framebind_host_ime_edit`] is, and for a selection with a commit or past the text's end.
///
/// # Safety
/// `units` is null or points to `len` readable units for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_ime_replace(
    host: i64,
    op: i32,
    units: *const u16,
    len: usize,
    start: i64,
    end: i64,
    select_start: i64,
    select_end: i64,
) -> bool {
    guarded("framebind_host_ime_replace", false, || {
        // SAFETY: the caller's duty.
        let Some(text) = (unsafe { read_units(units, len) }) else {
            return false;
        };
        host_of(host).as_deref_mut().is_some_and(|host| {
            host.ime_replace(op, text, (start, end), (select_start, select_end))
        })
    })
}

/// Hands the pasteboard's text to the app after a paste request. True when the focused field took
/// it, and a frame is wanted. A read-only field and a text that is empty, over [`MAX_TEXT_UNITS`]
/// or not valid UTF-16 change nothing. Rust's copy is wiped.
///
/// # Safety
/// `units` is null or points to `len` readable units for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_paste(host: i64, units: *const u16, len: usize) -> bool {
    guarded("framebind_host_paste", false, || {
        // SAFETY: the caller's duty.
        let Some(text) = (unsafe { read_units(units, len) }) else {
            return false;
        };
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.paste(text))
    })
}

/// The pasteboard took the copy request `serial`, so a cut removes its text now. True when a field
/// changed, and a frame is wanted.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_copied(host: i64, serial: i64) -> bool {
    guarded("framebind_host_copied", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.copied(serial))
    })
}

/// Writes the focused field's text from `start` to `end`, in UTF-16 units, into `out` and returns
/// the units written. At most [`MAX_IME_QUERY_UNITS`] are answered, and one more when `start` is
/// inside a surrogate pair, which is then answered whole. Offsets past the text are held to it. A
/// secret answers a bullet for each unit. -1 without a focused field, for a bad range, for a null
/// or misaligned `out` and when `capacity` is too small. Rust's copy is wiped.
///
/// # Safety
/// `out` is null or points to `capacity` units that are writable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_ime_text(
    host: i64,
    start: i64,
    end: i64,
    out: *mut u16,
    capacity: usize,
) -> i64 {
    guarded("framebind_host_ime_text", -1, || {
        // The answer is never longer.
        let capacity = capacity.min(MAX_IME_QUERY_UNITS + 1);
        let buffer: &mut [u16] = if capacity == 0 {
            &mut []
        } else {
            let Some(out) = writable(out) else {
                return -1;
            };
            // SAFETY: the caller gives at least `capacity` writable units at `out`, which is not
            // null and is aligned. The byte size is far below `isize::MAX`, and no other reference
            // to them exists.
            unsafe { std::slice::from_raw_parts_mut(out.as_ptr(), capacity) }
        };
        host_of(host)
            .as_deref()
            .map_or(-1, |host| host.ime_text(start, end, buffer))
    })
}

/// Writes the box of a UTF-16 range of the focused field into `out`, in window px: the part of the
/// range on its first line, or the caret for an empty range. A secret answers its row with no x and
/// no width, the same for any text. False without a painted focused field, for a bad range and for
/// a null or misaligned `out`.
///
/// # Safety
/// `out` is null or points to a `FramebindRect` that is writable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_ime_rect(
    host: i64,
    start: i64,
    end: i64,
    out: *mut WireRect,
) -> bool {
    guarded("framebind_host_ime_rect", false, || {
        let Some(out) = writable(out) else {
            return false;
        };
        let Some(rect) = host_of(host)
            .as_deref()
            .and_then(|host| host.ime_rect(start, end))
        else {
            return false;
        };
        // SAFETY: as in `framebind_host_take_request`.
        unsafe { out.as_ptr().write(rect) };
        true
    })
}

/// Writes the size that the app asked for its Mac window's content into `out`, in points, with `x`
/// and `y` 0: the size of a new window, or with `smallest` the least one. False when the app asked
/// for none, and for a null or misaligned `out`.
///
/// # Safety
/// As for [`framebind_host_ime_rect`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_window_size(
    host: i64,
    smallest: bool,
    out: *mut WireRect,
) -> bool {
    guarded("framebind_host_window_size", false, || {
        let Some(out) = writable(out) else {
            return false;
        };
        let Some(size) = host_of(host)
            .as_deref()
            .and_then(|host| host.window_size(smallest))
        else {
            return false;
        };
        // SAFETY: as in `framebind_host_take_request`.
        unsafe { out.as_ptr().write(size) };
        true
    })
}

/// The UTF-16 offset of the focused field nearest to a window point in physical px. A secret
/// answers its selection's end for any point. -1 without a painted focused field and for a point
/// that is not finite.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_ime_offset_at(host: i64, x_px: f32, y_px: f32) -> i64 {
    guarded("framebind_host_ime_offset_at", -1, || {
        host_of(host)
            .as_deref()
            .map_or(-1, |host| host.ime_offset_at(x_px, y_px))
    })
}

/// The shell's accessibility hook, `framebind_accessibility_hook_fn` in the header. Called on the
/// main thread with the attach's context when a flush is wanted. It posts one
/// `framebind_host_accessibility_flush` to the main queue and returns.
pub type AccessibilityHookFn = extern "C" fn(context: *mut c_void);

/// Connects the host's accessibility elements to the `UIView` or `NSView` that draws it, and keeps
/// the shell's hook. False for a null `view` or `hook`, another kind of object and a second attach.
///
/// # Safety
/// The call is on the main thread. `view` is null or points to a live Objective-C object, which the
/// shell keeps alive until `framebind_host_destroy` returns, since the elements retain it when the
/// system asks for their parent or frame. `hook` is null or a function that may be called with
/// `context` on the main thread until then, also from inside an export. It returns promptly, never
/// unwinds and calls no `framebind_host_*` function itself. `context` is never read here.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_accessibility_attach(
    host: i64,
    view: *mut c_void,
    hook: Option<AccessibilityHookFn>,
    context: *mut c_void,
) -> bool {
    guarded("framebind_host_accessibility_attach", false, || {
        let (Some(view), Some(hook)) = (NonNull::new(view), hook) else {
            return false;
        };
        let Some(mut held) = host_of(host) else {
            return false;
        };
        // SAFETY: the caller's duty.
        unsafe { held.accessibility_attach(view, hook, context) }
    })
}

/// Whether an assistive technology runs. The first that runs asks through the hook for the flush
/// that builds the tree, and none for the flush that drops it.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_accessibility_appear(host: i64, running: bool) {
    guarded("framebind_host_accessibility_appear", (), || {
        if let Some(host) = host_of(host).as_deref_mut() {
            host.accessibility_appear(running);
        }
    });
}

/// The view's elements, for UIKit's `accessibilityElements` and AppKit's `accessibilityChildren`:
/// an autoreleased `NSArray` (+0). The first question builds the tree. Null before the attach and
/// for a question the system asks from inside another export of this host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_accessibility_elements(host: i64) -> *mut c_void {
    guarded(
        "framebind_host_accessibility_elements",
        std::ptr::null_mut(),
        || {
            host_of(host)
                .as_deref_mut()
                .map_or(std::ptr::null_mut(), AppleHost::accessibility_elements)
        },
    )
}

/// The element at a point in the view's points, from its top left: an autoreleased element (+0), or
/// the attached view when the root is one element. Null where no element is, and as for
/// `framebind_host_accessibility_elements`.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_accessibility_hit_test(
    host: i64,
    x_pt: f64,
    y_pt: f64,
) -> *mut c_void {
    guarded(
        "framebind_host_accessibility_hit_test",
        std::ptr::null_mut(),
        || {
            host_of(host)
                .as_deref_mut()
                .map_or(std::ptr::null_mut(), |host| {
                    host.accessibility_hit_test(x_pt, y_pt)
                })
        },
    )
}

/// The element with the app's focus, for AppKit's `accessibilityFocusedUIElement`: an autoreleased
/// element (+0), or the attached view while nothing has the focus.
///
/// It does not build the first tree, so a program that only asks where the keyboard is costs the
/// app nothing: null until something asked for the elements or an assistive technology ran. Once a
/// tree was dropped, it builds the tree again.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_accessibility_focused(host: i64) -> *mut c_void {
    guarded(
        "framebind_host_accessibility_focused",
        std::ptr::null_mut(),
        || {
            host_of(host)
                .as_deref_mut()
                .map_or(std::ptr::null_mut(), AppleHost::accessibility_focused)
        },
    )
}

/// Runs the actions the elements queued, builds, updates or drops the tree, and posts the system's
/// notifications. True when an action ran, also one that panicked, and a frame is wanted. While a
/// question runs it does nothing, and the hook is called when the question ends.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_accessibility_flush(host: i64) -> bool {
    guarded("framebind_host_accessibility_flush", (), || {
        // This statement drops the guard of the host. The system may ask an element while a
        // notification is posted, and has to find the host free.
        let post = host_of(host)
            .as_deref_mut()
            .map(AppleHost::accessibility_flush);
        if let Some(post) = post {
            post();
        }
    });
    // In a guard of its own, so that a panic in an action or a post does not lose the frame that
    // shows what the earlier actions did.
    guarded("framebind_host_accessibility_flush", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(AppleHost::take_accessibility_frame)
    })
}

/// Logs `trees=<n> assistive=<0|1>` for the check run: the accessibility trees built so far, and
/// `assistive` as given.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_accessibility_report(host: i64, assistive: bool) {
    guarded("framebind_host_accessibility_report", (), || {
        if let Some(host) = host_of(host).as_deref() {
            host.accessibility_report(assistive);
        }
    });
}
