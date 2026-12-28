//! The widget gallery as a desktop app for Windows and Linux. The `app!` line below writes `fn
//! main`. On any other target the binary exits with the unsupported code.

// No console window beside a release build. A debug build keeps it for its log lines.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use framebind_core::View;
use framebind_desktop::LabScreen;
use framebind_gallery::{LabStart, Layout, gallery_with_overlay};
use framebind_look_glass::GLASS;
#[cfg(feature = "lab-https")]
use framebind_plugin_https_desktop::HttpsHalf;
use framebind_widgets::{SOFT, window_bar};

#[cfg(test)]
mod tests;

/// The window's title and the app's name in a Linux desktop's menu. `scripts/build-desktop.sh`
/// reads this line and `APP_ID`'s, so each stays on one line in this form.
const TITLE: &str = "Framebind Gallery";

/// A Linux desktop shows the app's notifications only with `<app id>.desktop` installed.
const APP_ID: &str = "dev.framebind.gallery";

/// Starts with the Soft look; the Lab page's Look switch offers Glass.
fn plain_gallery() -> impl View {
    gallery_with_overlay(SOFT, GLASS, Layout::Soft, header_bar)
}

/// Shows only where the app draws the window's frame, as on GNOME. The lab roots have none, as a
/// measure run needs no window buttons.
fn header_bar() -> Box<dyn View> {
    Box::new(window_bar(TITLE))
}

/// The root for the screen that the lab channel's `open` key names. A screen this app does not know
/// gets the plain gallery.
fn lab_root(screen: LabScreen) -> Box<dyn View> {
    let start = match screen {
        LabScreen::SmallChangeAtRest => LabStart::SmallChangeAtRest,
        LabScreen::CardFeed => LabStart::CardFeed,
        LabScreen::StackedSheets => LabStart::StackedSheets,
        LabScreen::Transition => LabStart::Transition,
        LabScreen::IslandDialog => LabStart::IslandDialog,
        LabScreen::TransitionBlendedDim => LabStart::TransitionBlendedDim,
        LabScreen::GlassWeight => LabStart::GlassWeight,
        LabScreen::Https => LabStart::Https,
        LabScreen::Images => LabStart::Images,
        _ => return Box::new(plain_gallery()),
    };
    start.root_with_looks(SOFT, GLASS, Layout::Soft)
}

/// For a measure build: allows the gallery's measure server alone and trusts [`LAB_CERTIFICATE`]
/// for it.
#[cfg(feature = "lab-https")]
fn https_half() -> HttpsHalf {
    use framebind_gallery::MEASURE_HOST;
    use framebind_plugin_https_desktop::DEFAULT_CONCURRENCY;
    HttpsHalf::new(&[MEASURE_HOST], DEFAULT_CONCURRENCY)
        .expect("MEASURE_HOST is a host and a port")
        .with_lab_anchor(MEASURE_HOST, LAB_CERTIFICATE)
}

/// The measure server's certificate. On Windows the half takes none, and the system has to trust
/// it.
#[cfg(feature = "lab-https")]
const LAB_CERTIFICATE: &[u8] = include_bytes!(env!(
    "FRAMEBIND_LAB_HTTPS_CA",
    "a lab-https build needs FRAMEBIND_LAB_HTTPS_CA, the absolute path of the measure server's certificate in DER"
));

framebind_desktop::app!(|| {
    use framebind_desktop::{AppConfig, RendererConfig, WindowIdentity};
    use framebind_plugin_connectivity_desktop::ConnectivityHalf;
    use framebind_plugin_demo_desktop::DemoHalf;
    use framebind_plugin_file_picker_desktop::FilePickerHalf;
    use framebind_plugin_live_update_desktop::LiveUpdateHalf;
    use framebind_plugin_notifications_desktop::NotificationsHalf;
    use framebind_plugin_secure_store_desktop::SecureStoreHalf;

    // The lab channel can switch renderer stages and start on a lab screen on a release build too.
    let config = AppConfig::new(plain_gallery)
        .with_window_identity(WindowIdentity::new(TITLE, APP_ID))
        .with_renderer(
            RendererConfig::new()
                .with_frame_report(true)
                .with_lab_override(true),
        )
        .with_lab_root(lab_root)
        .platform_half(ConnectivityHalf::new())
        .platform_half(DemoHalf::new(env!("CARGO_PKG_VERSION")))
        .platform_half(FilePickerHalf::new())
        .platform_half(LiveUpdateHalf::new())
        .platform_half(NotificationsHalf::new())
        // Keeps the gallery's values apart from another app's.
        .platform_half(SecureStoreHalf::new(APP_ID).expect("APP_ID is the window's app id"));
    // An app that sends requests registers the HTTPS half too, with the hosts it may reach:
    //
    //     .platform_half(
    //         HttpsHalf::new(&["api.example.com"], DEFAULT_CONCURRENCY)
    //             .expect("each host is a name, or a name and a port"),
    //     )
    //
    // Make it in this closure, before the app starts a thread: an old libcurl must be initialised
    // while the process has one thread only.
    #[cfg(feature = "lab-https")]
    let config = config.platform_half(https_half());
    config
});
