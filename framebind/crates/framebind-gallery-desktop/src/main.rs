//! The widget gallery as a desktop app on Windows and Linux: `framebind-desktop` hosts it, and
//! its `app!` line below writes this binary's `fn main`. On any other target the binary builds
//! and exits with the unsupported code.

// A release build on Windows is linked for the `windows` subsystem, so no console window opens
// beside the app; a debug build keeps the console for its log lines.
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

/// The window's title, and the app's name in a Linux desktop's menu. `scripts/build-desktop.sh` reads
/// this line and the next for the app's `.desktop` file, so each stays one line of this form.
const TITLE: &str = "Framebind Gallery";

/// The app id: a Linux desktop shows the app's notifications only with `<app id>.desktop` installed.
const APP_ID: &str = "dev.framebind.gallery";

/// The plain gallery: it starts with the Soft look, and the Lab page's Look switch offers Glass.
/// Neither desktop has a look package of its own.
fn plain_gallery() -> impl View {
    gallery_with_overlay(SOFT, GLASS, Layout::Soft, header_bar)
}

/// The window's header bar over the gallery: it shows only where the app draws the window's
/// frame (GNOME), and fills the top of the safe area, inside which the gallery keeps its pages.
/// The lab roots have none: a measure run needs no window buttons.
fn header_bar() -> Box<dyn View> {
    Box::new(window_bar(TITLE))
}

/// The root for the screen the lab channel's `open` key names, with the plain gallery's looks:
/// Soft at the start and Glass behind the Lab page's Look switch. A screen this app does not know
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

/// The HTTPS plugin's half of a measure build (`lab-https` in `Cargo.toml`): it allows the
/// gallery's measure server alone, and trusts [`LAB_CERTIFICATE`] for it. An ordinary gallery sends
/// no request and registers none, so its requests are answered as with no half.
#[cfg(feature = "lab-https")]
fn https_half() -> HttpsHalf {
    use framebind_gallery::MEASURE_HOST;
    use framebind_plugin_https_desktop::DEFAULT_CONCURRENCY;
    HttpsHalf::new(&[MEASURE_HOST], DEFAULT_CONCURRENCY)
        .expect("MEASURE_HOST is a host and a port")
        .with_lab_anchor(MEASURE_HOST, LAB_CERTIFICATE)
}

/// The measure server's certificate, which the half trusts for [`MEASURE_HOST`] alone. On Windows
/// the half takes no certificate, and the system has to trust it.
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

    // The gallery is the lab app: it reports GPU time and lets the lab channel switch renderer
    // stages on a release build and open on a lab screen, as on Android.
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
        // The window's own id, which keeps the gallery's values apart from another app's.
        .platform_half(SecureStoreHalf::new(APP_ID).expect("APP_ID is the window's app id"));
    // An app that sends requests registers the HTTPS half here too, with the hosts it may reach:
    //     .platform_half(
    //         HttpsHalf::new(&["api.example.com"], DEFAULT_CONCURRENCY)
    //             .expect("each host is a name, or a name and a port"),
    //     )
    // The hosts are constants, so `expect` stops a misspelt one at the first start. Make the half in
    // this closure, before the app starts a thread: an old libcurl is initialised in a process with
    // one thread only. More is in the README of `framebind-plugin-https-desktop`.
    #[cfg(feature = "lab-https")]
    let config = config.platform_half(https_half());
    config
});
