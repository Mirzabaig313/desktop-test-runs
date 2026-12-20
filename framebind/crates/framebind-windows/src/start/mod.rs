//! The start of the app's window on Windows, after `run`'s checks: the window's title, the lab
//! channel's backend, and on Windows the start itself (`win32`), in this order:
//!
//! 1. the process's DPI awareness, its first call of Windows' window functions;
//! 2. the system's fonts (`start_error=NoFonts` and exit 2 without one);
//! 3. the lab channel `FRAMEBIND_RENDERER`, read only when the app allows the lab override;
//! 4. the loop's wake event and deadline timer, and the close's release event
//!    (`start_error=EventLoop` and exit 4 when Windows refuses one);
//! 5. the app's core (`render_error=AppInit` and exit 2 when its root panics), the driver with
//!    the Windows input and field keys, the wake hook over the loop's wake;
//! 6. the window, hidden, with the driver's client; its first size draws the first frame and
//!    shows it;
//! 7. the loop, until the window closes; then, for exit code 3 (no backend draws) and outside the
//!    check run, a message box with a fixed sentence, since a program of the `windows` subsystem
//!    shows nothing else.
//!
//! The UI thread is no COM apartment yet: `CoInitializeEx` needs the `windows` crate's
//! `Win32_System_Com`, which this crate does not enable, and nothing here needs one. The text
//! services (W4a) and the clipboard's OLE calls (W4b) do; the call goes first in `win32::start`.

use std::path::Path;

use framebind_host::AppConfig;
use framebind_host::lab_property::{BackendChoice, merge};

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

/// The window's title: the file name of the program at `program`, without its extension, or
/// [`FALLBACK_TITLE`]. An app names no title of its own today.
pub(crate) fn window_title(program: Option<&Path>) -> String {
    program
        .and_then(Path::file_stem)
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(FALLBACK_TITLE)
        .to_owned()
}

/// `config` with the lab value `read` gives applied, and the one backend it names. `read` runs
/// only for an app that allows the lab override; an unset variable is an empty value. Ignored
/// pairs go to `info` as one count (`AppConfig::apply_lab_property`).
///
/// A copy of the Linux host's `lab_config`, which takes the display where this takes the
/// backend, kept until both read the channel in `framebind-host` (rule 20).
pub(crate) fn lab_config(
    config: AppConfig,
    read: impl FnOnce() -> Option<Vec<u8>>,
    info: &dyn Fn(&str),
) -> (AppConfig, Option<BackendChoice>) {
    if !config.renderer().allows_lab_override() {
        return (config, None);
    }
    let value = read().unwrap_or_default();
    // `apply_lab_property` drops the desktop keys, so the backend is read from the merge.
    let backend = merge(config.renderer(), &value).backend;
    (config.apply_lab_property(&value, info), backend)
}
