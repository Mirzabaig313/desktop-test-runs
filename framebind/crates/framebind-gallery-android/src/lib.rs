//! The widget gallery as an Android app: `framebind-android` hosts it, and this library, which
//! links the host and so exports its JNI entry points, is what the app's `MainActivity` loads.

use framebind_android::LabScreen;
use framebind_core::View;
use framebind_gallery::{
    Layout, MEASURE_HOST, gallery_on_card_feed_with_looks, gallery_on_island_dialog_with_looks,
    gallery_on_small_change_at_rest_with_looks, gallery_on_stacked_sheets_with_looks,
    gallery_on_transition_blended_dim_with_looks, gallery_on_transition_with_looks,
    gallery_with_looks, https_lab,
};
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

framebind_android::app!(|| {
    use framebind_android::{AppConfig, RendererConfig};

    // The gallery is the lab app: it reports GPU time and lets `debug.framebind.renderer` switch
    // renderer stages on a release build, and open on a lab frame with `open=s2`, `open=s3`,
    // `open=s6`, `open=s7` or `open=s9`, or on the HTTPS lab screen with `open=https`
    // (`open=s7,dim=blend` for S7 with the navigator's dim drawn
    // as a blended black layer).
    AppConfig::new(plain_gallery)
        .with_renderer(
            RendererConfig::new()
                .with_frame_report(true)
                .with_lab_override(true),
        )
        .with_lab_root(lab_root)
});
