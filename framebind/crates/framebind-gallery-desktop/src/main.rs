//! The widget gallery as a desktop app on Windows and Linux: `framebind-desktop` hosts it, and
//! its `app!` line below writes this binary's `fn main`. On any other target the binary builds
//! and exits with the unsupported code.

// A release build on Windows is linked for the `windows` subsystem, so no console window opens
// beside the app; a debug build keeps the console for its log lines.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use framebind_core::View;
use framebind_desktop::LabScreen;
use framebind_gallery::{
    Layout, MEASURE_HOST, gallery_on_card_feed_with_looks, gallery_on_island_dialog_with_looks,
    gallery_on_small_change_at_rest_with_looks, gallery_on_stacked_sheets_with_looks,
    gallery_on_transition_blended_dim_with_looks, gallery_on_transition_with_looks,
    gallery_with_looks, https_lab,
};
use framebind_look_glass::GLASS;
use framebind_widgets::SOFT;

#[cfg(test)]
mod tests;

/// The plain gallery: it starts with the Soft look, and the Lab page's Look switch offers Glass.
/// Neither desktop has a look package of its own.
fn plain_gallery() -> impl View {
    gallery_with_looks(SOFT, GLASS, Layout::Soft)
}

/// The root for the screen the lab channel's `open` key names, with the plain gallery's looks:
/// Soft at the start and Glass behind the Lab page's Look switch. A screen this app does not know
/// gets the plain gallery.
fn lab_root(screen: LabScreen) -> Box<dyn View> {
    let (start, glass, layout) = (SOFT, GLASS, Layout::Soft);
    match screen {
        LabScreen::SmallChangeAtRest => Box::new(gallery_on_small_change_at_rest_with_looks(
            start, glass, layout,
        )),
        LabScreen::CardFeed => Box::new(gallery_on_card_feed_with_looks(start, glass, layout)),
        LabScreen::StackedSheets => {
            Box::new(gallery_on_stacked_sheets_with_looks(start, glass, layout))
        }
        LabScreen::Transition => Box::new(gallery_on_transition_with_looks(start, glass, layout)),
        LabScreen::IslandDialog => {
            Box::new(gallery_on_island_dialog_with_looks(start, glass, layout))
        }
        LabScreen::TransitionBlendedDim => Box::new(gallery_on_transition_blended_dim_with_looks(
            start, glass, layout,
        )),
        LabScreen::Https => Box::new(https_lab(MEASURE_HOST, start)),
        _ => Box::new(plain_gallery()),
    }
}

framebind_desktop::app!(|| {
    use framebind_desktop::{AppConfig, RendererConfig};

    // The gallery is the lab app: it reports GPU time and lets the lab channel switch renderer
    // stages on a release build and open on a lab screen, as on Android.
    AppConfig::new(plain_gallery)
        .with_renderer(
            RendererConfig::new()
                .with_frame_report(true)
                .with_lab_override(true),
        )
        .with_lab_root(lab_root)
});
