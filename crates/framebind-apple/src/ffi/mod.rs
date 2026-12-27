//! The C functions the Swift shell calls, declared in `framebind_host.h`. Each export is a thin
//! shell: it runs its body in [`guarded`], looks the handle up, and calls a method of
//! [`AppleHost`] (or, for create, the steps in [`create`]). The checks are in those; nothing
//! here trusts a value from the shell.
//!
//! The shell calls every function on the main thread but `framebind_host_abi_version`, which it
//! may call from any thread. A debug build asserts the thread inside the guard
//! (`pthread_main_np`). The handle table is per thread, so a handle used on another thread finds
//! no host in a release build too.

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
#[cfg(any(test, feature = "lab"))]
use crate::lab::LabRun;
use crate::log::{self, LogFn, error_log, info_log};
use crate::scroll::ScrollArgs;
use crate::touch::TouchArgs;
use crate::{ABI_VERSION, AppConfig};

#[cfg(not(test))]
unsafe extern "C" {
    /// `int pthread_main_np(void)`: 1 on the main thread, 0 elsewhere.
    fn pthread_main_np() -> std::ffi::c_int;
}

unsafe extern "Rust" {
    /// The app's config, defined by `framebind_apple::app!` in the app's crate.
    ///
    /// # Safety
    /// A definition has this exact signature: `app!`'s expansion, in the app's own crate, which
    /// one rustc builds into the same archive as this one, so the types and the Rust ABI agree.
    /// If nothing defines the symbol, the app's link fails.
    fn __framebind_apple_app() -> AppConfig;
}

#[cfg(test)]
mod tests;

#[cfg(test)]
thread_local! {
    /// Set by a test: the next guarded call panics inside the guard.
    static PANIC_IN_GUARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Debug builds: the shell calls from the main thread. A failed assert panics inside the guard
/// and gives the entry's fallback with its `panic=` line. Tests run on other threads, so the
/// check is not in a test build; the Catalyst `--check` run covers it.
#[cfg(not(test))]
fn assert_main_thread() {
    // SAFETY: `pthread_main_np` takes no argument and reads nothing of this process.
    let on_main = unsafe { pthread_main_np() } != 0;
    debug_assert!(on_main, "the host's functions are for the main thread only");
}

#[cfg(test)]
fn assert_main_thread() {}

/// Runs `body`, turning a panic into `fallback` and a logged `panic=<entry>` line (the entry's
/// name, never the panic's message). The payload is dropped first, with [`drop_panic_payload`],
/// so one whose `Drop` panics does not unwind into the shell. A debug build asserts the main
/// thread first.
fn guarded<T>(entry: &'static str, fallback: T, body: impl FnOnce() -> T) -> T {
    run_guarded(entry, fallback, true, body)
}

/// [`guarded`] for the one export the shell may call from any thread.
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

/// The handle the shell keeps for `host`, or 0 when the main thread already holds
/// `handles::MAX_LIVE_HOSTS` hosts (logged as `render_error=TooManyHosts`; `host` is dropped).
fn hand_out(host: AppleHost) -> i64 {
    let raw = Box::into_raw(Box::new(host));
    // SAFETY: `raw` comes from `Box::into_raw` of an `AppleHost` just above. Once registered it
    // is freed only by `framebind_host_destroy`, after `handles::release` returns it, so it
    // stays live while the table hands it out; this function keeps no copy, so only the table's
    // guards reach it.
    if let Some(handle) = unsafe { handles::register(raw.cast()) } {
        return handle;
    }
    // SAFETY: `raw` came from `Box::into_raw` just above and the table refused it, so nothing
    // else holds it.
    let host = unsafe { Box::from_raw(raw) };
    host.log_error("render_error=TooManyHosts");
    0
}

/// One export's hold on its host: the only reference to it while it lives.
struct HostRef(handles::InUse);

impl std::ops::Deref for HostRef {
    type Target = AppleHost;

    fn deref(&self) -> &AppleHost {
        // SAFETY: `handles::register`'s duty: its one caller outside tests, `hand_out`, passes
        // addresses from `Box::into_raw` of an `AppleHost`, frees one the table took only after
        // `handles::release` returns it, and keeps no other use of it. `release` refuses a host
        // while an `InUse` holds it, so `framebind_host_destroy` cannot free it under this
        // guard; `lookup` refuses a second guard for the same host, so no `&mut` to it exists
        // elsewhere.
        unsafe { &*self.0.host().cast::<AppleHost>() }
    }
}

impl std::ops::DerefMut for HostRef {
    fn deref_mut(&mut self) -> &mut AppleHost {
        // SAFETY: as in `deref`: the host is live while this guard is, and this guard is the
        // only one, so this is the only reference to it.
        unsafe { &mut *self.0.host().cast::<AppleHost>() }
    }
}

/// The host `handle` names, when it names a live one on this thread: 0, a destroyed host's
/// handle, a handle used on another thread and a host another entry holds now find `None`. Each
/// export drops the guard before it returns.
fn host_of(handle: i64) -> Option<HostRef> {
    handles::lookup(handle).map(HostRef)
}

/// A lab value as the shell passed it, unread.
#[cfg(any(test, feature = "lab"))]
#[derive(Clone, Copy)]
struct LabValue {
    utf8: *const u8,
    len: usize,
}

/// The line for a lab value that is refused. It holds nothing of the value.
#[cfg(any(test, feature = "lab"))]
const BAD_LAB_VALUE_LINE: &str = "lab_error=BadValue";

/// `config` with the lab value applied, and the lab run it starts. An app that does not allow the
/// lab override is left as it is and its value is not read. A null value, one of 92 bytes or more
/// (refused by its length, unread) and one [`AppConfig::apply_lab_start`] refuses leave the
/// config as it is and write one fixed line to `errors`: the app then starts as without a value.
///
/// # Safety
/// `lab`'s pointer is null or points to `len` bytes readable for the call.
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
        // SAFETY: the pointer is not null and, by the caller's duty, `len` bytes are readable for
        // the call; `len` is under the limit, so the size fits an `isize`. The slice ends here.
        unsafe { std::slice::from_raw_parts(lab.utf8, lab.len) }
    };
    let (config, started) = config.apply_lab_start(value);
    if started.is_none() {
        errors(BAD_LAB_VALUE_LINE);
    }
    (config, started.map(|started| LabRun::new(started.screen)))
}

/// The steps of `framebind_host_create` and `framebind_host_create_lab` after the process-wide
/// installs: check the shell's values, read the fonts, get the app's config, build the host, hand
/// out its handle. A refusal is one fixed line on the shell's log and a 0.
///
/// # Safety
/// As `framebind_host_create`, and for `lab` as [`start_lab`].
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
    // A panic in the app's root closure is `render_error=AppInit`, as a panic building the app.
    let Some(config) = init_guarded(&errors, || {
        // SAFETY: `app!`'s expansion defines this symbol with the declaration's signature.
        unsafe { __framebind_apple_app() }
    }) else {
        return 0;
    };
    // A config that does not come from `app!` is refused before it is built.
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

/// The panic hook and the page lock, installed once per process before the app is built, so a
/// panic anywhere below prints its location only and every secret buffer the app makes is
/// locked. Tests install neither (the hook would hide a failing test's message; the page lock
/// is a process global).
#[cfg(not(test))]
fn install_process_wide(sink: Option<LogFn>) {
    use std::sync::Once;

    static HOOK: Once = Once::new();
    log::adopt_process_sink(sink);
    framebind_host::panic_hook::install_in(&HOOK, log::panic_sink);
    crate::page_lock::install(&*info_log(sink));
}

/// The version of these functions, as `framebind_host.h` defines `FRAMEBIND_HOST_ABI_VERSION`.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_abi_version() -> u32 {
    guarded_any_thread("framebind_host_abi_version", 0, || ABI_VERSION)
}

/// Starts a host and returns its handle, or 0 when it did not start (a fixed line is logged
/// through `log`).
///
/// # Safety
/// `fonts` is null (only with `n` of 0) or points to `n` entries readable for the call, and each
/// entry's `path` and `postscript_name` are null (only with a length of 0) or point to that many
/// readable bytes; `locale` likewise, for `locale_len` bytes. `log` is null or a function that
/// may be called from any thread and stays callable for the rest of the process: the host's log
/// closures, the render thread's among them, hold it, and so does the process-wide copy that
/// the panic hook, the `panic=` lines and the refusals of `framebind_host_destroy` write to.
/// That copy is the callback of the latest call of this function that passed one (a null `log`
/// leaves it as it is). The call is on the main thread.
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

/// [`framebind_host_create`] with a lab value: the text of the shell's `--lab` launch argument,
/// which chooses the page the app starts on and turns the frame report on or off (`open=list`,
/// `report=0`, joined by commas), and nothing else. The app starts whatever the value is; one that
/// is refused writes the fixed line `lab_error=BadValue`, and an app that did not ask for lab
/// starts does not read it. A host started on a value answers `framebind_host_lab_tick`. Only a build
/// with the crate's `lab` feature exports the two; a shell that calls one in another build does not
/// link.
///
/// # Safety
/// As [`framebind_host_create`], and `lab` is null or points to `lab_len` bytes readable for the
/// call.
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

/// One tick of the shell's lab timer, at `time_ns` on the frame clock: writes the lab line (the
/// CPU time and memory of the process, the frames and the gaps between them, as numbers) and, on a
/// run that flings its page, makes the next fling. A `LAB_*` code: `LAB_OFF` for a host that was
/// not started on a lab value and for a handle that names no host.
#[cfg(any(test, feature = "lab"))]
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_lab_tick(host: i64, time_ns: i64) -> i32 {
    guarded("framebind_host_lab_tick", LAB_OFF, || {
        host_of(host)
            .as_deref_mut()
            .map_or(LAB_OFF, |host| host.lab_tick(time_ns))
    })
}

/// Stops the host `host` names and frees it. A refused destroy (from a thread that does not own
/// the host, for a handle that names none, or while an entry holds the host) frees nothing and
/// logs a fixed line: a free there would be a use after free.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_destroy(host: i64) {
    guarded("framebind_host_destroy", (), || {
        if let Some(ptr) = handles::release(host) {
            // SAFETY: the table held `ptr` from `Box::into_raw` in `hand_out`, and `release` just
            // removed it, so no later entry reaches it and this is its only free; `release`
            // refuses a host an entry holds, so no reference to it is live.
            drop(unsafe { Box::from_raw(ptr.cast::<AppleHost>()) });
        } else if host != 0 {
            log::process_error(if handles::is_in_use(host) {
                "render_error=DestroyInUse"
            } else {
                "render_error=DestroyWrongThread"
            });
        }
    });
}

/// Draws into `layer` from now on. False for a null layer, a size outside the texture, after
/// [`framebind_host_enter_background`] until the app is shown again, or when Metal does not start
/// (logged as `render_error=...`).
///
/// # Safety
/// `layer` is null or points to a live Objective-C object, and the call is on the thread that
/// owns the layer (the main thread, for a layer in a view). The shell keeps its own reference to
/// the layer until `framebind_host_detach_layer` or `framebind_host_destroy` returns.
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
        // SAFETY: the caller's duty for `layer`.
        unsafe { held.attach_layer(layer, w_px, h_px) }
    })
}

/// The layer's size changed. False without a layer or for a size outside the texture.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_resize(host: i64, w_px: u32, h_px: u32) -> bool {
    guarded("framebind_host_resize", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.resize(w_px, h_px))
    })
}

/// Stops drawing and lets go of the layer; returns after the render thread dropped the backend.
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

/// The number of the newest frame committed with its present, displayed or not; `u64::MAX` when no frame will come (no layer, the
/// renderer stopped, or no such host), so nothing waits. Never blocks.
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

/// One frame at `now_ns`; true when the app wants another.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_frame(host: i64, now_ns: i64) -> bool {
    guarded("framebind_host_frame", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.frame(now_ns))
    })
}

/// The shell's wake hook, `framebind_wake_fn` in the header: called with the handle it was set
/// for, from any thread, when work waits for the main thread. It posts one
/// `framebind_host_deliver` for that handle to the main queue and returns.
pub type WakeFn = extern "C" fn(host: i64);

/// Sets the wake hook of the host `host` names, replacing an earlier one. When a wake is owed
/// already (a value sent while the root view was built), `wake` is called once before this
/// returns, on this thread. False for a null `wake` and for a handle that names no host.
///
/// The hook gets the handle, a number and never an address: a call that comes after
/// `framebind_host_destroy` (from a send that took the hook just before it) posts a delivery
/// that finds no host.
///
/// # Safety
/// `wake` is null or a function that may be called from any thread for the rest of the process:
/// the app's senders and picture jobs hold it, and a send that took it before the host ended may
/// call it once after. It returns promptly, never unwinds, and calls no `framebind_host_*`
/// function on the calling thread (it posts the delivery to the main queue). The call is on the
/// main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_set_wake(host: i64, wake: Option<WakeFn>) -> bool {
    guarded("framebind_host_set_wake", false, || {
        let Some(wake) = wake else {
            return false;
        };
        let Some(mut held) = host_of(host) else {
            return false;
        };
        // The caller's duty for `wake` is what `App::set_wake` asks of a hook: any thread, at
        // once, no call into the host, callable after the host's end.
        held.set_wake(host, wake);
        true
    })
}

/// Runs what waits for the main thread: the plugin replies and events, the `ui_channel` values
/// and `spawn` results, and the decoded pictures, with or without a layer. True when something
/// ran and frames come (a layer draws and the app is shown), and then a frame is wanted. Hidden,
/// it answers false unless the app keeps its text in the background, whose frames go on while
/// hidden.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_deliver(host: i64) -> bool {
    guarded("framebind_host_deliver", false, || {
        host_of(host).as_deref_mut().is_some_and(AppleHost::deliver)
    })
}

/// One touch of a finger, pen or mouse: `phase` is a `TOUCH_*` code, `kind` a `POINTER_*` code,
/// `id` the touch's number from 0 to 31 (the same from its began to its ended), the position in
/// px and the time in ns on the frame clock. `first` is true for a began while no other touch is
/// down. True when the app wants a frame; false for a code or an id the header does not name,
/// a position that is not finite, or a handle that names no host.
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

/// The pointer is at (`x_px`, `y_px`) in px with no button down, at `time_ns` on the frame clock: a
/// mouse or a trackpad over the window. True when the app wants a frame; false for a position that
/// is not finite (nothing changes, not even the last pointer time) and for a handle that names no
/// host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_hover(host: i64, x_px: f32, y_px: f32, time_ns: i64) -> bool {
    guarded("framebind_host_hover", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.hover(x_px, y_px, time_ns))
    })
}

/// The pointer left the window or is gone. True when the app wants a frame.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_hover_end(host: i64) -> bool {
    guarded("framebind_host_hover_end", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(AppleHost::hover_end)
    })
}

/// The cursor the element under the pointer asks for, a `FRAMEBIND_CURSOR_*` code; the arrow
/// before any hover, after a hover end and for a handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_cursor(host: i64) -> i32 {
    guarded("framebind_host_cursor", CURSOR_DEFAULT, || {
        host_of(host)
            .as_deref()
            .map_or(CURSOR_DEFAULT, AppleHost::cursor)
    })
}

/// A secondary click at (`x_px`, `y_px`) in px, at `time_ns` on the frame clock: the right button of
/// a mouse, two fingers on a trackpad or a Control-click. One call is the whole click, made as the
/// button goes down. The nearest element under it with a secondary click handler runs it
/// (`BuildCx::on_secondary_click_at`): a text field opens its menu there. True when the app wants a
/// frame; false, with nothing changed, for a position that is not finite, while a Back swipe runs
/// and for a handle that names no host. While the primary button is down it does nothing.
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

/// The items of a Mac's menu bar that do something now, as `MENU_ENABLED_*` bits: the focused
/// field's Cut, Copy, Paste and Select All, or with no field focused the app's own shortcuts of
/// Control and their letters, the sidebar's shortcut, and Back while the app can go back. 0 while an input method composes and for
/// a handle that names no host. Changes nothing and allocates nothing.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_menu_enabled(host: i64) -> u32 {
    guarded("framebind_host_menu_enabled", 0, || {
        host_of(host).as_deref().map_or(0, AppleHost::menu_enabled)
    })
}

/// One wheel notch or one phase of a trackpad scroll: `phase` is a `SCROLL_*` code, the position
/// and the scroll are in px (the scroll as the content moves), `vx` and `vy` are the release
/// velocity in px/s for an end and 0 otherwise, and the time is in ns on the frame clock. A
/// `SCROLL_CANCEL` ends a held scroll as an end with no velocity and a Back swipe as cancelled.
/// A trackpad begin that moves more across than down and to the right, with trackpad Back on and
/// a page to go back to, is offered to the app's scroll views first; when none takes it the
/// gesture is a Back swipe (`framebind_host_trackpad_back`). True when the app wants a frame, and
/// for a taken offer and a handled Back event; false for a phase the header does not name, a
/// value that is not finite, a begin, update or end of a Back swipe with a value that is not
/// finite in dp, or a handle that names no host.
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

/// Ends every gesture at `time_ns`: the system took the touches away, or the window lost the
/// focus. True when the app wants a frame.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_cancel_touches(host: i64, time_ns: i64) -> bool {
    guarded("framebind_host_cancel_touches", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.cancel_touches(time_ns))
    })
}

/// When the app next needs a frame for a timer or a sleeping ticker, in ns on the frame clock;
/// -1 for none, and for a handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_next_deadline_ns(host: i64) -> i64 {
    guarded("framebind_host_next_deadline_ns", -1, || {
        host_of(host)
            .as_deref()
            .map_or(-1, AppleHost::next_deadline_ns)
    })
}

/// The app is shown (`true`) or hidden (`false`). Hidden, it draws nothing and reports no
/// deadline. Hiding keeps the layer: an iPhone hides with [`framebind_host_enter_background`].
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_foreground(host: i64, foreground: bool) {
    guarded("framebind_host_foreground", (), || {
        if let Some(host) = host_of(host).as_deref_mut() {
            host.foreground(foreground);
        }
    });
}

/// The app enters the background on an iPhone, which refuses GPU work there: draws the frame with
/// secrets masked, clears what the app showed, waits for both at most 1 s, and lets go of the layer, all
/// within about 3 s. No layer is attached until [`framebind_host_foreground`] says the app is shown. False
/// when the cover is up also for an app that opted out: the page showed a secret as it left or less than about
/// 1 s before, or the
/// masked frame was not committed and completed, so the layer may show an earlier one. False also for a
/// handle that names no host. The shell asks [`framebind_host_cover`] before the call.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_enter_background(host: i64) -> bool {
    guarded("framebind_host_enter_background", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(AppleHost::enter_background)
    })
}

/// The privacy cover: `event` is a `COVER_EVENT_*` code for what the scene did, and the answer
/// `COVER_*` bits: whether the cover is up, and whether the shell attaches the layer again. `always` is
/// false for an app that opted out of the cover, which is then up only in the background, over a page that
/// shows a secret or showed one a moment ago, or a frame that was not masked. In either case it is up for as
/// long as the screen is captured in an app that hides all of itself then, and while a secret of before a
/// capture may still show.
/// The cover is up for a handle that names no host and after a panic. Allocates nothing.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_cover(host: i64, event: i32, always: bool) -> i32 {
    guarded("framebind_host_cover", COVER_UP, || {
        host_of(host)
            .as_deref_mut()
            .map_or(COVER_UP, |host| host.cover(event, always))
    })
}

/// The display scale, the font scale, the font weight adjustment and the system's dark setting.
/// False, with nothing changed, for a scale or a font scale out of range.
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

/// The system bars' insets in physical pixels: the safe area of the window (on Mac Catalyst the
/// title bar). A negative side counts as 0 and a side above the host's cap is capped. True when
/// the insets changed, and then a frame is wanted; false for no change and for a handle that
/// names no host.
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

/// What the shell runs on: `device` is a `FRAMEBIND_DEVICE_*` code, sent once, right after
/// create. Only an iPhone device build told `FRAMEBIND_DEVICE_IPHONE` hands a sensitive copy to
/// the shell; until told, a host is not an iPhone. True when taken; false for a code the header
/// does not name, for every call after the first one taken, and for a handle that names no host
/// (nothing changes).
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_device(host: i64, device: i32) -> bool {
    guarded("framebind_host_set_device", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_device(device))
    })
}

/// How close together the app sets its controls: `code` is a `FRAMEBIND_DENSITY_*` code. True when
/// it changed, and then a frame is wanted; false for no change, for a code the header does not
/// name and for a handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_density(host: i64, code: i32) -> bool {
    guarded("framebind_host_set_density", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_density(code))
    })
}

/// The display settings the system holds: `flags` is the OR of the `FRAMEBIND_DISPLAY_*` bits that
/// are on, so a bit not set turns that setting off. True when one changed, and then a frame is
/// wanted; false for no change, for a bit the header does not name (no setting changes) and for a
/// handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_display(host: i64, flags: u32) -> bool {
    guarded("framebind_host_set_display", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_display(flags))
    })
}

/// Whether the window looks like the one the user works in: on the Mac, whether it is the app's key
/// or main window. A host starts with true. True when it changed, and then a frame is wanted; false
/// for no change and for a handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_window_active(host: i64, active: bool) -> bool {
    guarded("framebind_host_set_window_active", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_window_active(active))
    })
}

/// Whether the window has the keyboard: on the Mac, whether it is the key window. A host starts with
/// true. True when it changed, and then a frame is wanted; false for no change and for a handle that
/// names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_window_focused(host: i64, focused: bool) -> bool {
    guarded("framebind_host_set_window_focused", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_window_focused(focused))
    })
}

/// Whether the system says that the screen is recorded, mirrored or shared. A host starts with false.
/// From the return on, no frame that is made shows a secret while it is true, unless the app chose to
/// hide nothing (`AppConfig::hide_in_capture`); [`framebind_host_cover`] then says whether the whole app
/// is covered. True when it changed, and after a panic in the app's code, which it may have heard of the
/// change in: a frame is then wanted at once. False for no change and for a handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_set_captured(host: i64, captured: bool) -> bool {
    guarded("framebind_host_set_captured", true, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.set_captured(captured))
    })
}

/// The colour of the page for the dark or light theme, as red, green, blue and alpha bytes from the
/// top byte down; 0 for a handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_page_color(host: i64, dark: bool) -> u32 {
    guarded("framebind_host_page_color", 0, || {
        host_of(host)
            .as_deref()
            .map_or(0, |host| host.page_color(dark))
    })
}

/// One back event: `kind` is a `FRAMEBIND_BACK_*` code, `fraction` the gesture's progress (read
/// for a progress only) and `edge` a `FRAMEBIND_EDGE_*` code (read for a start only; a number
/// the header does not name is no edge). True when the app handled it, and then a frame is
/// wanted; false for an unknown kind, a progress that is not finite, a back nothing handles
/// (the platform's turn) and a handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_back(host: i64, kind: i32, fraction: f32, edge: i32) -> bool {
    guarded("framebind_host_back", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.back(kind, fraction, edge))
    })
}

/// Whether a back now would be handled by the app (a page to pop). The shell reads it after every
/// call into Rust and every frame; false for a handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_can_go_back(host: i64) -> bool {
    guarded("framebind_host_can_go_back", false, || {
        host_of(host).as_deref().is_some_and(AppleHost::can_go_back)
    })
}

/// Whether a two-finger horizontal swipe, a trackpad scroll that no scroll view of the app takes
/// with its direction, goes back. Off when a host is made; a handle that names no host changes
/// nothing.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_trackpad_back(host: i64, on: bool) {
    guarded("framebind_host_trackpad_back", (), || {
        if let Some(host) = host_of(host).as_deref_mut() {
            host.set_trackpad_back(on);
        }
    });
}

/// One phase of a left-edge pan: `phase` is a `FRAMEBIND_SWIPE_*` code, `dx_px` the move since
/// the last call in px (to the right is positive) and `vx_px_per_s` the release speed for an end.
/// True when the app handled the back event the phase made, and then a frame is wanted. False,
/// with nothing changed, for a phase the header does not name, a begin, move or end with a value
/// that is not finite or not finite in dp at the host's scale, a move or an end with no swipe
/// running, a begin when the app cannot go back and no swipe runs, a handle that names no host,
/// and every phase but a cancel while no layer is attached.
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

/// One hardware key press: `key` is a `FRAMEBIND_KEY_*` code, `character` the key's Unicode scalar
/// (for `FRAMEBIND_KEY_CHARACTER` only, 0 for every other code), `modifiers` the
/// `FRAMEBIND_MOD_*` bits, `repeat` true for a held key's repeat and `soft` true for a key the
/// text system makes (a soft Backspace). Returns the `FRAMEBIND_KEY_HANDLED` bit when the app
/// took the key (the shell then does not pass it on) and the `FRAMEBIND_KEY_FRAME` bit when a
/// frame is wanted. 0, with nothing changed, for a code or a bit the header does not name, a
/// `character` that is not a Unicode scalar, is a control character or comes with another code,
/// a press the shell passes on to UIKit (a plain character while a field has the focus, every
/// hardware key while a field composes, Command-V while the text input view holds a focused
/// field, Command and Control shortcuts that are the system's)
/// and a handle that names no host.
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

/// `out`, when it is not null and is aligned for `T`: a write through it is then sound if the
/// caller's duty (a live `T` for the call) holds.
fn writable<T>(out: *mut T) -> Option<NonNull<T>> {
    NonNull::new(out).filter(|pointer| pointer.as_ptr().is_aligned())
}

/// The most units a slice of `u16` can hold: `from_raw_parts` needs a byte size of at most
/// `isize::MAX`.
const MAX_SLICE_UNITS: usize = isize::MAX as usize / std::mem::size_of::<u16>();

/// The shell's text as a slice. `len` of 0 is the empty text whatever the pointer is (Swift's
/// empty array has no base address); a longer text than [`MAX_TEXT_UNITS`], and a null or
/// misaligned pointer with a length, are `None`.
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
    // SAFETY: the caller's duty gives `len` readable units at `pointer`; the pointer is not null
    // and is aligned (checked above), and `len` is at most `MAX_TEXT_UNITS`, so the byte size
    // is far below `isize::MAX`.
    Some(unsafe { std::slice::from_raw_parts(pointer.as_ptr(), len) })
}

/// The shell tells whether its text input view holds the keyboard (is first responder). While a
/// field has the focus and it does not, a character key is the app's to type. False until the
/// first call; a handle that names no host is ignored.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_text_view(host: i64, held: bool) {
    guarded("framebind_host_text_view", (), || {
        if let Some(host) = host_of(host).as_deref_mut() {
            host.text_view(held);
        }
    });
}

/// Takes the oldest platform request into `out`: a `FRAMEBIND_REQUEST_*` kind, its flags, its
/// numbers and, for a copy, a link or a share, the length of the text that
/// `framebind_host_request_text` then gives.
/// Off the iPhone a sensitive copy and every clear are dropped before the shell sees them.
/// The shell calls it after every call into the host and every frame, until it answers false.
/// False when none waits, for a null or misaligned `out` (nothing is taken then) and for a handle
/// that names no host.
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
        // SAFETY: the caller's duty gives a writable `FramebindRequest` at `out`, which is not
        // null and is aligned (`writable`); the layouts agree (`tests/header.rs`, `ime/tests.rs`).
        unsafe { out.as_ptr().write(request) };
        true
    })
}

/// The text of the copy, link or share request taken last, as UTF-16 into `out`, which holds
/// `capacity` units: the units written, after which Rust's copy is wiped. -1, with `out`
/// unwritten, when no text is held, for a null or misaligned `out` with a `capacity` above 0,
/// when `capacity` is below the text's length (the text stays), and for a handle that names no
/// host. The held text is wiped as well when the next request is taken and when the host is
/// destroyed.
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
        // Only the bound `from_raw_parts_mut` has: a copy may be longer than a field's default
        // limit (an app's `clipboard_copy` takes any text), and `request_text` refuses a buffer
        // shorter than the copy.
        let capacity = capacity.min(MAX_SLICE_UNITS);
        let buffer: &mut [u16] = if capacity == 0 {
            &mut []
        } else {
            let Some(out) = writable(out) else {
                return -1;
            };
            // SAFETY: the caller's duty gives `capacity` writable units at `out`; the pointer is
            // not null and is aligned (`writable`), `capacity` was cut to `MAX_SLICE_UNITS`, so the
            // byte size is at most `isize::MAX` and never exceeds the caller's, and no other
            // reference to them exists.
            unsafe { std::slice::from_raw_parts_mut(out.as_ptr(), capacity) }
        };
        host_of(host)
            .as_deref_mut()
            .map_or(-1, |host| host.request_text(buffer))
    })
}

/// What the focused field asks of the keyboard, and its selection, into `out`. False without a
/// focused field, for a null or misaligned `out` and for a handle that names no host.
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

/// What the focused field's text is, for `textContentType`: a `FRAMEBIND_CONTENT_*` code.
/// `FRAMEBIND_CONTENT_NONE` for a field with no autofill hint, without a focused field and for a
/// handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_content_type(host: i64) -> i32 {
    guarded("framebind_host_content_type", CONTENT_NONE, || {
        host_of(host)
            .as_deref()
            .map_or(CONTENT_NONE, AppleHost::content_type)
    })
}

/// One edit from the text system: `op` is a `FRAMEBIND_EDIT_*` code, `units` the `len` UTF-16
/// units of a commit's or compose's text (null with `len` 0 for no text), `a` and `b` the op's
/// numbers. True when a frame is wanted (a field took the edit). False, with nothing changed, for
/// an op or an action or menu code the header does not name, a negative offset, a reversed
/// selection, a cursor outside `int32_t`, a text that is null with a length, over 512 Ki units,
/// misaligned or not valid UTF-16 (a lone surrogate), a missing text for a commit or compose,
/// and a handle that names no host.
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
        // SAFETY: the caller's duty for `units` and `len`.
        let Some(text) = (unsafe { read_units(units, len) }) else {
            return false;
        };
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.ime_edit(op, Some(text), a, b))
    })
}

/// One text from the text system in place of a range, as one batch: `op` is `EDIT_COMMIT` or
/// `EDIT_COMPOSE` and `units` its text, the caret after it. `start` and `end` are the range it
/// replaces in UTF-16 units, or -1 and -1 for the composition or the selection; `select_start` and
/// `select_end` the part of a composed text to select, counted from its start, or -1 and -1. All of
/// it goes to the field that has the focus when the call begins: when one step makes the app move
/// the focus, the rest is dropped and its text wiped. True when a frame is wanted. False, with
/// nothing changed, for any other op, a negative offset but for -1 and -1, a reversed range, a
/// selection with a commit or past the text's end, a text [`framebind_host_ime_edit`] refuses, and
/// a handle that names no host.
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
        // SAFETY: the caller's duty for `units` and `len`.
        let Some(text) = (unsafe { read_units(units, len) }) else {
            return false;
        };
        host_of(host).as_deref_mut().is_some_and(|host| {
            host.ime_replace(op, text, (start, end), (select_start, select_end))
        })
    })
}

/// The pasteboard's text after a paste request: `units` holds `len` UTF-16 units (null with
/// `len` 0 is the empty text, which changes nothing). True when the focused field took it, and
/// then a frame is wanted. False, with nothing changed, without a focused field, for a read-only
/// field, a text that is null with a length, over [`MAX_TEXT_UNITS`], misaligned or not valid
/// UTF-16 (a lone surrogate), and a handle that names no host. Rust's decoded copy is wiped.
///
/// # Safety
/// `units` is null or points to `len` readable units for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn framebind_host_paste(host: i64, units: *const u16, len: usize) -> bool {
    guarded("framebind_host_paste", false, || {
        // SAFETY: the caller's duty for `units` and `len`.
        let Some(text) = (unsafe { read_units(units, len) }) else {
            return false;
        };
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.paste(text))
    })
}

/// The pasteboard took the copy request with `serial`: a cut's text goes now. True when a field
/// changed, and then a frame is wanted. False for a serial no cut waits for, a negative serial
/// (nothing changes) and a handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_copied(host: i64, serial: i64) -> bool {
    guarded("framebind_host_copied", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(|host| host.copied(serial))
    })
}

/// The focused field's text of the UTF-16 range `start..end`, written as UTF-16 into `out`, which
/// holds `capacity` units: the units written. A range longer than
/// [`MAX_IME_QUERY_UNITS`] answers its first `MAX_IME_QUERY_UNITS` units; offsets past the text
/// are held to it; a start on a surrogate pair's second half moves back to the pair's first, so
/// the answer is at most one unit longer than the range (or the cap); a secret answers a bullet
/// per unit. -1, with `out` unwritten, without a focused
/// field, for a negative offset, an `end` before `start`, a null or misaligned `out` with a
/// `capacity` above 0, a `capacity` below the answer, and a handle that names no host. Rust's
/// copy of the answer is wiped once written or refused.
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
        // The answer is at most the cap and a pair's first half, so the slice needs no more of
        // the caller's buffer.
        let capacity = capacity.min(MAX_IME_QUERY_UNITS + 1);
        let buffer: &mut [u16] = if capacity == 0 {
            &mut []
        } else {
            let Some(out) = writable(out) else {
                return -1;
            };
            // SAFETY: the caller's duty gives `capacity` writable units at `out`; the pointer is
            // not null and is aligned (`writable`), `capacity` was cut to at most the caller's,
            // so the slice is inside the caller's buffer and its byte size far below
            // `isize::MAX`, and no other reference to it exists.
            unsafe { std::slice::from_raw_parts_mut(out.as_ptr(), capacity) }
        };
        host_of(host)
            .as_deref()
            .map_or(-1, |host| host.ime_text(start, end, buffer))
    })
}

/// The box of the focused field's UTF-16 range `start..end` in window px, into `out`: the part of
/// the range on its first line, or the caret's box for an empty range. A secret answers its row
/// with no x and no width, the same for any text and range. False, with `out` unwritten, without
/// a focused field or before its first paint, for a negative offset, an `end` before `start`, a
/// null or misaligned `out`, and a handle that names no host.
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
        // SAFETY: the caller's duty gives a writable `FramebindRect` at `out`, which is not null
        // and is aligned (`writable`); the layouts agree (`tests/header.rs`, `ime/tests.rs`).
        unsafe { out.as_ptr().write(rect) };
        true
    })
}

/// The UTF-16 offset of the focused field nearest to the window point (`x_px`, `y_px`), in
/// physical px. A secret answers its selection's end for any point. -1 without a focused field
/// or before its first paint, for a point that is not finite, and for a handle that names no
/// host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_ime_offset_at(host: i64, x_px: f32, y_px: f32) -> i64 {
    guarded("framebind_host_ime_offset_at", -1, || {
        host_of(host)
            .as_deref()
            .map_or(-1, |host| host.ime_offset_at(x_px, y_px))
    })
}

/// The shell's accessibility hook, `framebind_accessibility_hook_fn` in the header: called with
/// the context of the attach, on the main thread, when a flush is wanted. It posts one
/// `framebind_host_accessibility_flush` to the main queue and returns.
pub type AccessibilityHookFn = extern "C" fn(context: *mut c_void);

/// Connects the accessibility elements of the host `host` names to `view`, the `UIView` (on the
/// native Mac the `NSView`) that draws it, and keeps the shell's hook. False, with nothing kept,
/// for a null `view` or `hook`, an object that is not such a view, a second attach and a handle
/// that names no host.
///
/// # Safety
/// `view` is null or points to a live Objective-C object, which the shell keeps alive until
/// `framebind_host_destroy` returns: the elements retain it when the system asks for what holds
/// them and for their frames. `hook` is null or a function that may be called with `context` on the main
/// thread until then, from inside an export or an element's method: it returns promptly, never
/// unwinds and calls no `framebind_host_*` function before it returns. `context` is never read
/// here. The call is on the main thread.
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
        // SAFETY: the caller's duty for `view`.
        unsafe { held.accessibility_attach(view, hook, context) }
    })
}

/// The shell's reading of the assistive technologies: the first that runs asks, through the
/// hook, for the flush that builds the tree; none running asks for the one that drops it. A
/// handle that names no host and a host with no view attached change nothing.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_accessibility_appear(host: i64, running: bool) {
    guarded("framebind_host_accessibility_appear", (), || {
        if let Some(host) = host_of(host).as_deref_mut() {
            host.accessibility_appear(running);
        }
    });
}

/// The view's elements, for UIKit's `accessibilityElements` and AppKit's `accessibilityChildren`: an
/// autoreleased `NSArray` (+0). The first question builds the tree. Null before the attach, for a
/// handle that names no host, and for a question the system asks from inside another export of this
/// host.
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

/// The system's hit test of the view at (`x_pt`, `y_pt`) in its points, from its top left: an autoreleased element (+0),
/// or the attached view when the root is one element. Null where no element is, for a point that
/// is not finite, and in the cases of `framebind_host_accessibility_elements`.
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

/// The element the app's focus is on, for AppKit's `accessibilityFocusedUIElement` of the view: an
/// autoreleased element (+0), or the attached view while the focus is on nothing. Until a tree is
/// dropped (30 s unasked, a turn-off, a hide or a lock while on) it builds no tree, so a program
/// that asks where the keyboard is costs an app nothing: null until something asked for the
/// elements or an assistive technology ran, and in the cases of
/// `framebind_host_accessibility_elements`. After a drop it builds the tree again.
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

/// Runs what the elements queued, in order, builds or drops the tree as
/// `framebind_host_accessibility_appear` asked, syncs, and posts the system's notifications. True when
/// an action ran, one that panicked included, and then a frame is wanted. False with nothing to
/// do, while a question runs (the hook is called when it ends), before the attach and for a handle
/// that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_accessibility_flush(host: i64) -> bool {
    guarded("framebind_host_accessibility_flush", (), || {
        // The guard of the host goes with this statement: the system may ask the view or an element
        // while a notification is posted, and the question then finds the host free.
        let post = host_of(host)
            .as_deref_mut()
            .map(AppleHost::accessibility_flush);
        if let Some(post) = post {
            post();
        }
    });
    // Asked for after that guard: a panic in an action or in a post does not lose the frame that
    // shows what the actions before it did. A panicking post loses the rest of this flush's
    // notifications.
    guarded("framebind_host_accessibility_flush", false, || {
        host_of(host)
            .as_deref_mut()
            .is_some_and(AppleHost::take_accessibility_frame)
    })
}

/// Writes `trees=<n> assistive=<0|1>` to the host's log, for the check run: the accessibility
/// trees built so far, and `assistive` as given. Nothing for a handle that names no host.
#[unsafe(no_mangle)]
pub extern "C" fn framebind_host_accessibility_report(host: i64, assistive: bool) {
    guarded("framebind_host_accessibility_report", (), || {
        if let Some(host) = host_of(host).as_deref() {
            host.accessibility_report(assistive);
        }
    });
}
