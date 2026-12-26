//! The window's security duties on Windows that depend on the build of Windows:
//! what a window is kept out of captures with, whether its title bar can
//! follow a dark theme, and the fixed `limit=` lines a build below an API's minimum writes at
//! start. All of it is a function of the build number, so it is tested on any machine; the calls
//! themselves are `win32`'s.
//!
//! The build number comes from `RtlGetVersion`, which reports the real build: `GetVersionExW`
//! reports the build the program's manifest names, and a program with none sees Windows 8.

#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the build number, the window's display affinity and its title bar's theme"
)]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

/// The first build of Windows 10 version 2004, which leaves a window with
/// `WDA_EXCLUDEFROMCAPTURE` out of every capture.
pub(crate) const EXCLUDE_FROM_CAPTURE_BUILD: u32 = 19041;

/// The first build of Windows 11 (22000), which takes `DWMWA_USE_IMMERSIVE_DARK_MODE`.
pub(crate) const DARK_TITLE_BAR_BUILD: u32 = 22000;

/// `SetWindowDisplayAffinity`'s values (`winuser.h`).
pub(crate) const WDA_NONE: u32 = 0x00;
pub(crate) const WDA_MONITOR: u32 = 0x01;
pub(crate) const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;

/// Whether this build leaves the window in captures: a local test build, with the
/// `allow-screenshots` feature and debug assertions.
pub(crate) const ALLOW_SCREENSHOTS: bool =
    allows_screenshots(cfg!(feature = "allow-screenshots"), cfg!(debug_assertions));

/// The feature alone is not enough: any crate of a build can turn it on, and a release must not ship
/// with it.
pub(crate) const fn allows_screenshots(has_feature: bool, has_debug_assertions: bool) -> bool {
    has_feature && has_debug_assertions
}

/// The line such a build writes at start, so a log shows it.
pub(crate) const SCREENSHOTS_ALLOWED_LINE: &str = "screenshots=allowed";

/// The line when Windows refuses the window's display affinity: the window shows in captures.
pub(crate) const AFFINITY_REFUSED_LINE: &str = "warning=DisplayAffinity";

/// The line when Windows Error Reporting refuses to leave the heap out of its dumps.
pub(crate) const CRASH_HEAP_LINE: &str = "warning=WerFlags";

/// The line when Windows refuses the session's lock messages: a lock does not mask the app.
pub(crate) const SESSION_UNWATCHED_LINE: &str = "warning=SessionNotification";

/// An API this build of Windows lacks, and the line that says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Limit {
    /// Below 2004 the window shows black in a capture instead of being left out of it.
    CaptureMonitor,
    /// Below Windows 11 the title bar stays light in a dark theme.
    LightTitleBar,
}

impl Limit {
    /// Every limit, in the order of their lines.
    pub(crate) const ALL: [Limit; 2] = [Limit::CaptureMonitor, Limit::LightTitleBar];

    /// The first build that has the API.
    pub(crate) const fn minimum_build(self) -> u32 {
        match self {
            Limit::CaptureMonitor => EXCLUDE_FROM_CAPTURE_BUILD,
            Limit::LightTitleBar => DARK_TITLE_BAR_BUILD,
        }
    }

    /// The fixed line written once at start below [`Limit::minimum_build`].
    pub(crate) const fn line(self) -> &'static str {
        match self {
            Limit::CaptureMonitor => "limit=capture_monitor",
            Limit::LightTitleBar => "limit=light_title_bar",
        }
    }
}

/// The lines written at start on `build`, in order: each limit below its build, then
/// [`SCREENSHOTS_ALLOWED_LINE`] when the build allows screenshots (then the capture limit does
/// not apply: nothing is kept out). A build of 0, one that could not be read, is taken as the
/// oldest, so every limit is written.
pub(crate) fn start_lines(build: u32, allow_screenshots: bool) -> Vec<&'static str> {
    let mut lines: Vec<&'static str> = Limit::ALL
        .into_iter()
        .filter(|limit| build < limit.minimum_build())
        .filter(|limit| !(allow_screenshots && *limit == Limit::CaptureMonitor))
        .map(Limit::line)
        .collect();
    if allow_screenshots {
        lines.push(SCREENSHOTS_ALLOWED_LINE);
    }
    lines
}

/// The display affinity a window gets on `build`: none when screenshots are allowed;
/// `WDA_EXCLUDEFROMCAPTURE` from 2004 on; `WDA_MONITOR` below, which is what Windows makes of the
/// other value there, asked for by name.
pub(crate) const fn display_affinity(build: u32, allow_screenshots: bool) -> u32 {
    if allow_screenshots {
        WDA_NONE
    } else if build >= EXCLUDE_FROM_CAPTURE_BUILD {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_MONITOR
    }
}

/// Whether the title bar's theme is set on `build`: from Windows 11 on; an undocumented value of
/// older builds is not used.
pub(crate) const fn sets_title_bar(build: u32) -> bool {
    build >= DARK_TITLE_BAR_BUILD
}
