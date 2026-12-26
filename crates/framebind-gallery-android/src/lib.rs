//! The widget gallery as an Android app: `framebind-android` hosts it, and this library, which
//! links the host and so exports its JNI entry points, is what the app's `MainActivity` loads.

use framebind_android::LabScreen;
use framebind_core::View;
use framebind_gallery::{LabStart, Layout, gallery_with_looks};
use framebind_look_glass::GLASS;
use framebind_widgets::SOFT;

#[cfg(all(test, not(target_os = "android")))]
mod tests;

/// The plain gallery: it starts with the Soft look, Android's look, and the Lab page's Look switch
/// offers Glass.
fn plain_gallery() -> impl View {
    gallery_with_looks(SOFT, GLASS, Layout::Soft)
}

/// The root for the screen the lab property's `open` key names, with the plain gallery's looks:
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
        LabScreen::List | LabScreen::ListFlings => LabStart::List,
        LabScreen::Text => LabStart::Text,
        LabScreen::Fields => LabStart::Fields,
        _ => return Box::new(plain_gallery()),
    };
    start.root_with_looks(SOFT, GLASS, Layout::Soft)
}

framebind_android::app!(|| {
    use framebind_android::{AppConfig, RendererConfig};

    // The gallery is the lab app: it reports GPU time and lets `debug.framebind.renderer` switch
    // renderer stages on a release build, and open on a lab frame with `open=s2`, `open=s3`,
    // `open=s6`, `open=s7` or `open=s9`, on the HTTPS lab screen with `open=https`, on the
    // Images page with `open=images`, or on the List, Text or Fields page with `open=list`,
    // `open=text` or `open=fields`
    // (`open=glass_weight` for the calibration scene of the glass weight,
    // `open=s7,dim=blend` for S7 with the navigator's dim drawn
    // as a blended black layer).
    AppConfig::new(plain_gallery)
        .with_renderer(
            RendererConfig::new()
                .with_frame_report(true)
                .with_lab_override(true),
        )
        .with_lab_root(lab_root)
});
