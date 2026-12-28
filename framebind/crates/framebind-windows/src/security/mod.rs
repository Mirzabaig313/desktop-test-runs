//! What the window's protection depends on: the build of Windows decides how it is kept out of
//! captures and whether its title bar can be dark.
//!
//! The build comes from `RtlGetVersion`. `GetVersionExW` reports the version the program's manifest
//! names, or Windows 8 without one.

#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the build number, the window's display affinity and its title bar's theme"
)]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

/// Windows 10 version 2004, the first with `WDA_EXCLUDEFROMCAPTURE`.
pub(crate) const EXCLUDE_FROM_CAPTURE_BUILD: u32 = 19041;

/// The first Windows 11, which has `DWMWA_USE_IMMERSIVE_DARK_MODE`.
pub(crate) const DARK_TITLE_BAR_BUILD: u32 = 22000;

/// `SetWindowDisplayAffinity`'s values, from `winuser.h`.
pub(crate) const WDA_NONE: u32 = 0x00;
pub(crate) const WDA_MONITOR: u32 = 0x01;
pub(crate) const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;

/// Whether captures may show the window: only in a local test build.
pub(crate) const ALLOW_SCREENSHOTS: bool =
    allows_screenshots(cfg!(feature = "allow-screenshots"), cfg!(debug_assertions));

/// The feature alone is not enough, since any crate of a build can turn it on. Release builds have
/// no debug assertions and never allow screenshots.
pub(crate) const fn allows_screenshots(has_feature: bool, has_debug_assertions: bool) -> bool {
    has_feature && has_debug_assertions
}

pub(crate) const SCREENSHOTS_ALLOWED_LINE: &str = "screenshots=allowed";

/// Windows refused the display affinity, so captures show the window.
pub(crate) const AFFINITY_REFUSED_LINE: &str = "warning=DisplayAffinity";

/// Windows Error Reporting refused to leave the heap out of crash dumps.
pub(crate) const CRASH_HEAP_LINE: &str = "warning=WerFlags";

/// Windows refused the session's lock messages, so a lock does not mask the app.
pub(crate) const SESSION_UNWATCHED_LINE: &str = "warning=SessionNotification";

/// Something this build of Windows cannot do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Limit {
    /// The window is black in a capture instead of missing from it.
    CaptureMonitor,
    /// The title bar stays light in a dark theme.
    LightTitleBar,
}

impl Limit {
    /// In the order of their lines.
    pub(crate) const ALL: [Limit; 2] = [Limit::CaptureMonitor, Limit::LightTitleBar];

    /// The first build without this limit.
    pub(crate) const fn minimum_build(self) -> u32 {
        match self {
            Limit::CaptureMonitor => EXCLUDE_FROM_CAPTURE_BUILD,
            Limit::LightTitleBar => DARK_TITLE_BAR_BUILD,
        }
    }

    /// Logged at start on an older build.
    pub(crate) const fn line(self) -> &'static str {
        match self {
            Limit::CaptureMonitor => "limit=capture_monitor",
            Limit::LightTitleBar => "limit=light_title_bar",
        }
    }
}

/// The lines to log at start. A `build` of 0, which could not be read, counts as the oldest. The
/// capture limit is left out when screenshots are allowed, since nothing is kept out then.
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

/// Before version 2004 Windows treats `WDA_EXCLUDEFROMCAPTURE` as `WDA_MONITOR`, so that is asked
/// for by name.
pub(crate) const fn display_affinity(build: u32, allow_screenshots: bool) -> u32 {
    if allow_screenshots {
        WDA_NONE
    } else if build >= EXCLUDE_FROM_CAPTURE_BUILD {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_MONITOR
    }
}

/// Older builds have an undocumented value for this, which is not used.
pub(crate) const fn sets_title_bar(build: u32) -> bool {
    build >= DARK_TITLE_BAR_BUILD
}
