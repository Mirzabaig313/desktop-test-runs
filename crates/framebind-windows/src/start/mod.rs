//! Starts the app's window. `win32` has the steps, whose order matters:
//!
//! - The DPI awareness comes first, before any window. A single-threaded COM apartment makes a
//!   hidden window of its own.
//! - The process gets its app id as soon as the config names it, since the notifications plugin
//!   waits for it.
//! - The app gets its folders and its picture decoder before it is built.
//! - The COM apartment ends after every COM object is gone.
//!
//! Of the program's arguments only `--check` is read. Windows adds `-Embedding` when it starts the
//! program for a click on a notification.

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

/// For a program without a file name.
const FALLBACK_TITLE: &str = "Framebind";

/// The title of the app's `identity`, else the program's file name without its extension.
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

/// Windows' limit: <https://learn.microsoft.com/windows/win32/shell/appids>. The notifications
/// plugin has the same one.
const MAX_PROCESS_APP_ID_CHARS: usize = 128;

/// Windows refused the app id.
const APP_ID_LINE: &str = "warning=AppId";

/// The app id is longer than [`MAX_PROCESS_APP_ID_CHARS`], which is allowed on Linux.
const LONG_APP_ID_LINE: &str = "limit=app_id";

/// Gives the process its app id through `set`, which returns whether Windows took it. Notifications
/// and the taskbar go by that id. An app without a usable id posts no notifications, and the
/// taskbar groups it by the program's path. The start goes on in every case.
pub(crate) fn name_process(
    identity: Option<WindowIdentity>,
    set: impl FnOnce(&str) -> bool,
    errors: &Log,
) {
    let app_id = identity.map(|identity| identity.app_id());
    let Some(app_id) = app_id.filter(|app_id| WindowIdentity::is_app_id(app_id)) else {
        return;
    };
    // An app id is ASCII, so its bytes are its characters.
    if app_id.len() > MAX_PROCESS_APP_ID_CHARS {
        errors(LONG_APP_ID_LINE);
    } else if !set(app_id) {
        errors(APP_ID_LINE);
    }
}

/// `config` with the lab value applied, and the backend that the value names.
#[cfg(any(test, feature = "lab"))]
pub(crate) fn lab_config(
    config: AppConfig,
    read: impl FnOnce() -> Option<Vec<u8>>,
    info: &dyn Fn(&str),
) -> (AppConfig, Option<BackendChoice>) {
    let (config, choices) = lab_channel::lab_config(config, read, info);
    (config, choices.backend)
}

/// Whether a `CoInitializeEx` that returned `result` needs a `CoUninitialize`. Every success does,
/// also `S_FALSE` for an apartment that was there before.
pub(crate) const fn apartment_entered(result: i32) -> bool {
    result >= 0
}
