//! The widget gallery as an Android app. The app's `MainActivity` loads this library.

use framebind_android::LabScreen;
use framebind_core::View;
use framebind_gallery::{LabStart, Layout, gallery_with_looks};
use framebind_look_glass::GLASS;
use framebind_widgets::SOFT;

#[cfg(all(test, not(target_os = "android")))]
mod tests;

/// Starts with the Soft look; the Lab page's Look switch offers Glass.
fn plain_gallery() -> impl View {
    gallery_with_looks(SOFT, GLASS, Layout::Soft)
}

/// The root for the screen that the lab property's `open` key names. A screen this app does not
/// know gets the plain gallery.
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
        LabScreen::List | LabScreen::ListFlings => LabStart::List,
        LabScreen::Text => LabStart::Text,
        LabScreen::Fields => LabStart::Fields,
        _ => return Box::new(plain_gallery()),
    };
    start.root_with_looks(SOFT, GLASS, Layout::Soft)
}

framebind_android::app!(|| {
    use framebind_android::{AppConfig, RendererConfig};

    // On a release build too, `debug.framebind.renderer` can switch renderer stages and, with
    // `open=<screen>`, start on a lab screen.
    AppConfig::new(plain_gallery)
        .with_renderer(
            RendererConfig::new()
                .with_frame_report(true)
                .with_lab_override(true),
        )
        .with_lab_root(lab_root)
});
