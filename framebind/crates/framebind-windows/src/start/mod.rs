//! The start of the app's window on Windows, after `run`'s checks: the window's title (the
//! app's [`WindowIdentity`] title, else the program's file name), the lab channel's backend,
//! and on Windows the start itself (`win32`), in this order:
//!
//! 1. the process's DPI awareness, its first call of Windows' window functions;
//! 2. the UI thread's COM apartment, single-threaded (`CoInitializeEx` with
//!    `COINIT_APARTMENTTHREADED`), which the text services and the clipboard's OLE calls need;
//!    a refusal writes `warning=ComApartment` and the start goes on. It comes after the
//!    awareness, since such an apartment makes a hidden window of its own;
//! 3. the system's fonts (`start_error=NoFonts` and exit 2 without one);
//! 4. the lab channel `FRAMEBIND_RENDERER`, in a build with the crate's `lab` feature only, and
//!    read there only when the app allows the lab override;
//! 5. the loop's wake event and deadline timer, and the close's release event
//!    (`start_error=EventLoop` and exit 4 when Windows refuses one);
//! 6. the app's core (`render_error=AppInit` and exit 2 when its root panics), the driver with
//!    the Windows input and field keys, the wake hook over the loop's wake;
//! 7. the window, hidden, with the driver's client; its first size draws the first frame and
//!    shows it;
//! 8. the loop, until the window closes; then, when no backend started (exit 3) and outside the
//!    check run, a message box with a fixed sentence, since a program of the `windows` subsystem
//!    shows nothing else. The apartment ends last (`CoUninitialize`).

use std::path::Path;

#[cfg(any(test, feature = "lab"))]
use framebind_host::AppConfig;
use framebind_host::app_config::WindowIdentity;
#[cfg(any(test, feature = "lab"))]
use framebind_host::driver::{BackendChoice, lab_channel};

#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the window's surface for its backend: the window outlives the backend"
)]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

/// The title of a window whose program has no file name of its own.
const FALLBACK_TITLE: &str = "Framebind";

/// The window's title: the title of the app's `identity` when it named one that passes its
/// checks (the host refused a bad one at start, so one is never set), else the file name of the
/// program at `program`, without its extension, or [`FALLBACK_TITLE`]. Windows has no app id of
/// the app's: the taskbar groups windows by the program's path.
pub(crate) fn window_title(identity: Option<WindowIdentity>, program: Option<&Path>) -> String {
    if let Some(identity) = identity.filter(WindowIdentity::is_valid) {
        return identity.title().to_owned();
    }
    program
        .and_then(Path::file_stem)
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(FALLBACK_TITLE)
        .to_owned()
}

/// `config` with the lab value `read` gives applied, and the one backend it names
/// (`lab_channel::lab_config`).
#[cfg(any(test, feature = "lab"))]
pub(crate) fn lab_config(
    config: AppConfig,
    read: impl FnOnce() -> Option<Vec<u8>>,
    info: &dyn Fn(&str),
) -> (AppConfig, Option<BackendChoice>) {
    let (config, choices) = lab_channel::lab_config(config, read, info);
    (config, choices.backend)
}

/// Whether a `CoInitializeEx` that answered `result` needs its `CoUninitialize`: every success
/// does (`S_OK`, and `S_FALSE` for an apartment the thread had), no failure does
/// (`RPC_E_CHANGED_MODE` for a thread of another kind).
pub(crate) const fn apartment_entered(result: i32) -> bool {
    result >= 0
}
