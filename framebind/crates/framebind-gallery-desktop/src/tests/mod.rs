//! The desktop gallery's `app!` line, its looks and the lab root's screens.

use framebind_core::View;
use framebind_core::testing::instances;
use framebind_desktop::{LabScreen, WindowIdentity, ZeroOnFreeChoice};
use framebind_gallery::{Layout, gallery_with_looks};
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::SOFT;

#[cfg(any(target_os = "linux", target_os = "windows"))]
mod images_page;

use crate::{__framebind_desktop_app, FRAMEBIND_ZERO_ON_FREE, lab_root, plain_gallery};

#[test]
fn the_app_line_zeroes_freed_memory() {
    assert_eq!(FRAMEBIND_ZERO_ON_FREE, ZeroOnFreeChoice::On);
    // The host's `run` marks the config, so the line's own is unmarked.
    assert_eq!(
        __framebind_desktop_app().zero_on_free(),
        ZeroOnFreeChoice::NotDeclared
    );
}

/// The id is the name of the `.desktop` file that `scripts/build-desktop.sh` writes.
#[test]
fn the_app_line_names_the_window() {
    let identity = WindowIdentity::new("Framebind Gallery", "dev.framebind.gallery");
    assert!(identity.is_valid());
    assert_eq!(__framebind_desktop_app().window_identity(), Some(identity));
}

/// The HTTPS half is in a measure build only.
#[test]
fn the_app_line_registers_the_plugins_halves() {
    let halves = if cfg!(feature = "lab-https") { 7 } else { 6 };
    let config = format!("{:?}", __framebind_desktop_app());
    assert!(
        config.contains(&format!("platform_halves: {halves},")),
        "{config}"
    );
}

fn started_on(screen: LabScreen) -> TestApp {
    let mut app = TestApp::new(|| lab_root(screen));
    app.settle();
    app
}

#[test]
fn the_card_feed_case_starts_the_feed() {
    let mut app = started_on(LabScreen::CardFeed);
    assert!(app.shows(&Finder::label("Card 1")), "the feed's first card");
    assert_eq!(app.app().next_deadline_ns(), None);
}

#[test]
fn the_glass_weight_case_keeps_drawing_its_scene() {
    let mut app = TestApp::new(|| lab_root(LabScreen::GlassWeight));
    let drawn = (0..100).filter(|_| app.frame()).count();
    assert_eq!(drawn, 100);
}

#[test]
fn the_https_case_starts_the_https_lab() {
    let mut app = started_on(LabScreen::Https);
    assert!(app.shows(&Finder::label("Send request")), "the HTTPS card");
    app.assert_at_rest();
}

#[test]
fn open_images_opens_the_page() {
    let mut app = started_on(LabScreen::Images);
    assert!(app.shows(&Finder::label("Images")), "the page's title");
    assert!(app.shows(&Finder::label("Mountain by a lake")), "the hero");
    app.assert_at_rest();
}

/// The fills of the Lab page, with "Glass" tapped on its Look switch when `glass`.
fn lab_fills(root: fn() -> Box<dyn View>, glass: bool) -> Vec<[f32; 4]> {
    // Tall, as a row below the fold is not in the accessibility tree.
    let config = TestAppConfig {
        height_px: 6000,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, root);
    app.settle();
    tap_first(&mut app, "Lab");
    if glass {
        tap_first(&mut app, "Glass");
    }
    instances(app.scene())
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

fn tap_first(app: &mut TestApp, label: &str) {
    let (x, y) = app.nodes(&Finder::label(label))[0].middle_dp();
    app.tap_at(x, y);
    app.settle();
}

#[test]
fn the_plain_gallery_starts_soft_and_offers_glass() {
    let plain = || -> Box<dyn View> { Box::new(plain_gallery()) };
    let soft = || -> Box<dyn View> { Box::new(gallery_with_looks(SOFT, SOFT, Layout::Soft)) };
    assert_eq!(
        lab_fills(plain, false),
        lab_fills(soft, false),
        "Soft at start"
    );
    // Without a Glass look the switch shows the Glass layout in Soft's colours.
    assert_ne!(
        lab_fills(plain, true),
        lab_fills(plain, false),
        "the Look switch's Glass button changes the Lab page"
    );
    assert_ne!(
        lab_fills(plain, true),
        lab_fills(soft, true),
        "the Glass look comes from the app's start"
    );
}

/// Hidden until the host says that the app draws the frame.
#[test]
fn the_window_bar_shows_where_the_app_draws_the_frame() {
    use framebind_core::{Edges, WindowFrame};
    let close = Finder::label("Close");
    let mut app = TestApp::new(plain_gallery);
    app.settle();
    assert!(!app.shows(&close));
    let mut frame = WindowFrame::default();
    frame.app_draws_frame = true;
    app.app_mut().set_safe_area(Edges {
        top: 47.0,
        ..Edges::default()
    });
    app.app_mut().set_window_frame(frame);
    app.settle();
    assert!(app.shows(&close));
    assert!(app.shows(&Finder::label("Framebind Gallery")));
}
