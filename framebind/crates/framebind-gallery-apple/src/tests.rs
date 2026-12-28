//! The gallery's lab root on Apple: what each case of `LabScreen` starts on, in the Glass look; and
//! the plugins' halves its `app!` line registers.

use std::sync::Arc;

use framebind_apple::LabScreen;
use framebind_core::{Density, View};
use framebind_gallery::LabStart;
use framebind_host::host::HostCore;
use framebind_host::plugin_halves::ShellPlugins;
use framebind_host::testing::{self, recording_log};
use framebind_plugin_https_apple::ALLOWED_HOSTS_INFO_KEY;
use framebind_test::{FIXTURE_FONT, Finder, TestApp};
use framebind_text::{Font, FontCollection};

use crate::{__framebind_apple_app, lab_root, lab_start, plain_gallery};

/// A settled app on `root` in `density`.
fn settled<V: View + 'static>(root: impl FnOnce() -> V + 'static, density: Density) -> TestApp {
    let mut app = TestApp::new(root);
    app.app_mut().set_density(density);
    app.settle();
    app
}

/// Whether a node of the tree reads exactly `line`, as its label or its value.
fn shows_text(app: &mut TestApp, line: &str) -> bool {
    app.tree()
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some(line) || n.value() == Some(line))
}

#[test]
fn each_lab_screen_opens_its_page() {
    let marks = [
        (LabScreen::List, "Row 1"),
        (LabScreen::ListFlings, "Row 1"),
        (
            LabScreen::Text,
            "The quick brown fox jumps over the lazy dog.",
        ),
        (LabScreen::Fields, "Email"),
        (LabScreen::CardFeed, "Card 1"),
        (LabScreen::SmallChangeAtRest, "Card 1"),
        (LabScreen::StackedSheets, "Done"),
        (LabScreen::IslandDialog, "Done"),
        (LabScreen::Transition, "Open"),
        (LabScreen::TransitionBlendedDim, "Open"),
        (LabScreen::Https, "Send request"),
        (LabScreen::Images, "Mountain by a lake"),
    ];
    // Touch is the iPhone's density, Compact the Mac's.
    for density in [Density::Touch, Density::Compact] {
        for (screen, mark) in marks {
            let mut app = settled(move || lab_root(screen), density);
            assert!(shows_text(&mut app, mark), "{screen:?} in {density:?}");
        }
        let mut home = settled(plain_gallery, density);
        for (_, mark) in marks {
            assert!(!shows_text(&mut home, mark), "{mark} is not on Home");
        }
    }
}

/// The pages above share marks (both List starts, the frames of one scene), so this asks the
/// mapping itself.
#[test]
fn each_lab_screen_has_its_start() {
    let starts = [
        (LabScreen::SmallChangeAtRest, LabStart::SmallChangeAtRest),
        (LabScreen::CardFeed, LabStart::CardFeed),
        (LabScreen::StackedSheets, LabStart::StackedSheets),
        (LabScreen::Transition, LabStart::Transition),
        (LabScreen::IslandDialog, LabStart::IslandDialog),
        (
            LabScreen::TransitionBlendedDim,
            LabStart::TransitionBlendedDim,
        ),
        (LabScreen::GlassWeight, LabStart::GlassWeight),
        (LabScreen::Https, LabStart::Https),
        (LabScreen::Images, LabStart::Images),
        (LabScreen::List, LabStart::List),
        (LabScreen::ListFlings, LabStart::List),
        (LabScreen::Text, LabStart::Text),
        (LabScreen::Fields, LabStart::Fields),
    ];
    for (screen, start) in starts {
        assert_eq!(lab_start(screen), Some(start), "{screen:?}");
    }
}

#[test]
fn a_started_page_has_the_apps_look() {
    // The List page of the Glass layout has time headers, which the Soft one does not.
    let mut app = settled(|| lab_root(LabScreen::List), Density::Touch);
    assert!(app.shows(&Finder::label("Today")));
}

#[test]
fn the_gallery_allows_a_lab_start() {
    let renderer = __framebind_apple_app().renderer();
    assert!(renderer.allows_lab_override());
    assert!(renderer.wants_frame_report(), "on without a lab start");
}

/// The host refuses a second half for a channel, so seven taken halves are seven plugins'.
#[test]
fn the_app_line_registers_the_plugins_halves() {
    let (lines, log) = recording_log();
    let font = Font::from_bytes(FIXTURE_FONT.to_vec(), 0).expect("the fixture font parses");
    let fonts = FontCollection::single(font);
    let app = __framebind_apple_app();
    drop(HostCore::with_shell_plugins(
        fonts,
        Arc::new(log),
        app,
        ShellPlugins::None,
    ));
    let halves: Vec<_> = testing::lines(&lines)
        .into_iter()
        .filter(|line| line.starts_with("plugin_hal"))
        .collect();
    assert_eq!(halves, ["plugin_halves=7"], "none refused as a duplicate");
}

/// The HTTPS half of an ordinary build reads its allowed hosts from the bundle, so a host in either
/// plist would open it. An exception to App Transport Security would weaken every build.
#[test]
fn the_galleries_plists_allow_no_host() {
    for plist in [
        include_str!("../../../apple/Gallery/Info.plist"),
        include_str!("../../../apple/Gallery/Info-mac.plist"),
    ] {
        assert!(plist.contains("CFBundleIdentifier"), "the app's plist");
        assert!(!plist.contains(ALLOWED_HOSTS_INFO_KEY));
        assert!(!plist.contains("NSAppTransportSecurity"));
    }
}
