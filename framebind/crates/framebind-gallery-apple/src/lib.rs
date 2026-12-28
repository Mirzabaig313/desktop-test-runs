//! The widget gallery as an Apple app: `framebind-apple` hosts it, and this static library, which
//! links the host and so carries its C functions, is what the Swift shell links.

use framebind_apple::LabScreen;
use framebind_core::{Density, Rgba, View};
use framebind_gallery::{LabStart, Layout, gallery_with_looks};
use framebind_look_glass::GLASS;
use framebind_plugin_https_apple::{DEFAULT_CONCURRENCY, HttpsHalf};
use framebind_widgets::LookInput;

#[cfg(test)]
mod tests;

/// The plain gallery: Glass is the look on Apple devices, and the Lab page's Look switch goes
/// between Glass and Soft.
fn plain_gallery() -> impl View {
    gallery_with_looks(GLASS, GLASS, Layout::Glass)
}

/// The gallery's start for the screen the launch argument `--lab open=<name>` names, or `None`
/// for a screen this app does not know.
fn lab_start(screen: LabScreen) -> Option<LabStart> {
    Some(match screen {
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
        _ => return None,
    })
}

/// The root for `screen`, with the plain gallery's looks. A screen this app does not know gets
/// the plain gallery.
fn lab_root(screen: LabScreen) -> Box<dyn View> {
    match lab_start(screen) {
        Some(start) => start.root_with_looks(GLASS, GLASS, Layout::Glass),
        None => Box::new(plain_gallery()),
    }
}

/// The Glass look's page colour in each theme and density: what the layer shows before the first
/// frame and behind a resize. It comes from the look, so a change of the look's background needs
/// no edit in the Swift shell. The two densities differ (a Mac window's grey is not the phone's),
/// so the host's density picks the one that the first frame will draw.
fn glass_page(dark: bool, density: Density) -> Rgba {
    GLASS.theme(LookInput::new(dark, density)).colors.background
}

/// The HTTPS plugin's half. It allows no host: the gallery's `Info.plist` names none, so every call is
/// answered with the refusal, as in the Android gallery.
#[cfg(not(feature = "lab-https"))]
fn https_half() -> HttpsHalf {
    HttpsHalf::from_info_plist(DEFAULT_CONCURRENCY)
}

/// The HTTPS plugin's half of a measure build (`lab-https` in `Cargo.toml`): it allows the gallery's
/// measure server alone, and trusts [`LAB_CERTIFICATE`] for it.
#[cfg(feature = "lab-https")]
fn https_half() -> HttpsHalf {
    use framebind_gallery::MEASURE_HOST;
    let half = HttpsHalf::new(&[MEASURE_HOST], DEFAULT_CONCURRENCY)
        .expect("MEASURE_HOST is a host and a port");
    #[cfg(target_vendor = "apple")]
    let half = half.with_lab_anchor(MEASURE_HOST, LAB_CERTIFICATE);
    half
}

/// The measure server's certificate. Off Apple systems the half has no session to trust it in.
#[cfg(feature = "lab-https")]
#[cfg_attr(
    not(target_vendor = "apple"),
    expect(dead_code, reason = "only Apple's half takes a certificate")
)]
const LAB_CERTIFICATE: &[u8] = include_bytes!(env!(
    "FRAMEBIND_LAB_HTTPS_CA",
    "a lab-https build needs FRAMEBIND_LAB_HTTPS_CA, the absolute path of the measure server's certificate in DER"
));

framebind_apple::app!(|| {
    use framebind_apple::{AppConfig, RendererConfig};
    use framebind_plugin_connectivity_apple::ConnectivityHalf;
    use framebind_plugin_demo_apple::DemoHalf;
    use framebind_plugin_file_picker_apple::FilePickerHalf;
    use framebind_plugin_live_update_apple::LiveUpdateHalf;
    use framebind_plugin_notifications_apple::NotificationsHalf;
    use framebind_plugin_secure_store_apple::SecureStoreHalf;

    // The gallery is the lab app: its Lab page shows the frame report's render time, scene cost
    // and GPU time, so the backend makes one. Every frame pays for it (a `Scene::cost_routed`
    // walk, a lock and two message sends), so a comparison run turns it off with the launch
    // argument `--lab report=0`, which a release build takes too; `--lab report=0,open=list`
    // also starts on the List page (`lab_root`).
    AppConfig::new(plain_gallery)
        .with_page_colors(glass_page)
        .with_renderer(
            RendererConfig::new()
                .with_frame_report(true)
                .with_lab_override(true),
        )
        .with_lab_root(lab_root)
        .platform_half(https_half())
        .platform_half(ConnectivityHalf::new())
        .platform_half(FilePickerHalf::new())
        .platform_half(DemoHalf::new())
        .platform_half(LiveUpdateHalf::new())
        .platform_half(NotificationsHalf::new())
        .platform_half(SecureStoreHalf::new())
});
