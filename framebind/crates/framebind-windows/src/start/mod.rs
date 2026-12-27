//! The start of the app's window on Windows, after `run`'s checks: the window's title (the
//! app's [`WindowIdentity`] title, else the program's file name), the process's app id, the lab
//! channel's backend, and on Windows the start itself (`win32`), in this order:
//!
//! 1. the process's DPI awareness, its first call of Windows' window functions;
//! 2. the process's app id ([`name_process`]), as soon as the app's config names it: a plugin's
//!    half that posts notifications waits for it from the moment the config made the half;
//!    `limit=app_id` for an id too long for Windows, `warning=AppId` when Windows refuses it, and
//!    the start goes on;
//! 3. what the app gets before it is built: its own folders (`known_folder`; `limit=folders` when
//!    it gets none) and, in a build with the crate's `pictures` feature, the decoder of its picture
//!    files;
//! 4. the UI thread's COM apartment, single-threaded (`CoInitializeEx` with
//!    `COINIT_APARTMENTTHREADED`), which the text services and the clipboard's OLE calls need;
//!    a refusal writes `warning=ComApartment` and the start goes on. It comes after the
//!    awareness, since such an apartment makes a hidden window of its own;
//! 5. the system's fonts (`start_error=NoFonts` and exit 2 without one);
//! 6. the lab channel `FRAMEBIND_RENDERER`, in a build with the crate's `lab` feature only, and
//!    read there only when the app allows the lab override;
//! 7. the loop's wake event and deadline timer, and the close's release event
//!    (`start_error=EventLoop` and exit 4 when Windows refuses one);
//! 8. the app's core (`render_error=AppInit` and exit 2 when its root panics), the driver with
//!    the Windows input and field keys, the wake hook over the loop's wake;
//! 9. the window, hidden, with the driver's client; its first size draws the first frame and
//!    shows it;
//! 10. the loop, until the window closes; then, when no backend started (exit 3) and outside the
//!     check run, a message box with a fixed sentence, since a program of the `windows` subsystem
//!     shows nothing else. The apartment ends last (`CoUninitialize`).
//!
//! Of the program's arguments only `--check` is read (`check_requested`). Every other one is
//! ignored, `-Embedding` among them, with which Windows starts the program for a click on one of
//! its notifications.

use std::path::Path;

#[cfg(any(test, feature = "lab"))]
use framebind_host::AppConfig;
use framebind_host::app_config::WindowIdentity;
#[cfg(any(test, feature = "lab"))]
use framebind_host::driver::{BackendChoice, lab_channel};
use framebind_host::host::Log;

#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the call for the folder of the user's local app data, and the free of its text"
)]
mod known_folder;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the process's app id, the UI thread's apartment, and the window's surface for its \
              backend: the window outlives the backend"
)]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

/// The title of a window whose program has no file name of its own.
const FALLBACK_TITLE: &str = "Framebind";

/// The window's title: the title of the app's `identity` when it named one that passes its
/// checks (the host refused a bad one at start, so one is never set), else the file name of the
/// program at `program`, without its extension, or [`FALLBACK_TITLE`].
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

/// The longest app id Windows takes for a process, in characters ("Application User Model IDs",
/// Microsoft's page). The notifications plugin's Windows half takes no longer one either
/// (`MAX_APP_ID_CHARS`).
const MAX_PROCESS_APP_ID_CHARS: usize = 128;

/// The line when Windows refuses the process's app id. It holds neither the id nor a code.
const APP_ID_LINE: &str = "warning=AppId";

/// The line of an app whose id is too long for Windows ([`MAX_PROCESS_APP_ID_CHARS`]), and fine on
/// Linux.
const LONG_APP_ID_LINE: &str = "limit=app_id";

/// Gives the process the app id of `identity` through `set`, which says whether Windows took it.
/// The app's notifications come under that id, and the taskbar groups the app's windows by it. With
/// no id for Windows `set` is not called: the app then posts no notification, and the taskbar
/// groups by the program's path. That is so for an app with no id, for one that is none
/// ([`WindowIdentity::is_app_id`]; Windows refuses a space, which no app id has), and for one over
/// [`MAX_PROCESS_APP_ID_CHARS`], which writes [`LONG_APP_ID_LINE`] on `errors`. A refusal writes
/// [`APP_ID_LINE`]. The start goes on in every case.
pub(crate) fn name_process(
    identity: Option<WindowIdentity>,
    set: impl FnOnce(&str) -> bool,
    errors: &Log,
) {
    let app_id = identity.map(|identity| identity.app_id());
    let Some(app_id) = app_id.filter(|app_id| WindowIdentity::is_app_id(app_id)) else {
        return;
    };
    // An app id is ASCII: its bytes are its characters.
    if app_id.len() > MAX_PROCESS_APP_ID_CHARS {
        errors(LONG_APP_ID_LINE);
    } else if !set(app_id) {
        errors(APP_ID_LINE);
    }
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
