//! The widget gallery as an Apple app: `framebind-apple` hosts it, and this static library, which
//! links the host and so carries its C functions, is what the Swift shell links.

use framebind_core::{Density, Rgba};
use framebind_look_glass::GLASS;
use framebind_widgets::LookInput;

/// The Glass look's page colour in each theme and density: what the layer shows before the first
/// frame and behind a resize. It comes from the look, so a change of the look's background needs
/// no edit in the Swift shell. The two densities differ (a Mac window's grey is not the phone's),
/// so the host's density picks the one that the first frame will draw.
fn glass_page(dark: bool, density: Density) -> Rgba {
    GLASS
        .theme(LookInput::new(dark, density, false, false, false))
        .colors
        .background
}

framebind_apple::app!(|| {
    use framebind_apple::{AppConfig, RendererConfig};

    // The gallery is the lab app: its Lab page shows the frame report's render time, scene cost
    // and GPU time, so the backend makes one. Every frame pays for it (a `Scene::cost_routed`
    // walk, a lock and two message sends) and the Apple host has no switch to turn it off, as
    // Android's `report=0`; a comparison run needs the report off first.
    // Glass is the look on Apple devices, and the Lab page's Look switch goes between Glass and
    // Soft.
    AppConfig::new(|| {
        framebind_gallery::gallery_with_looks(GLASS, GLASS, framebind_gallery::Layout::Glass)
    })
    .with_page_colors(glass_page)
    .with_renderer(RendererConfig::new().with_frame_report(true))
});
