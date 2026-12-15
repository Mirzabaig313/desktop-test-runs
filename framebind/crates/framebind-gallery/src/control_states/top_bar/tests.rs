//! The top bar's card shows the bar in both forms, and the Widgets page holds it.

use accesskit::Role;
use framebind_core::View;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::column;

fn phone() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 3200,
        scale: 2.0,
        ..TestAppConfig::default()
    }
}

/// The card alone, in a column as the Widgets page holds it.
fn alone() -> impl View {
    column((super::top_bar_card(),))
}

/// The heights of the three bars' titles, in dp, top to bottom.
fn title_heights(app: &mut TestApp) -> Vec<f64> {
    let headings = app.nodes(&Finder::role(Role::Heading));
    ["Details", "Gallery"]
        .iter()
        .flat_map(|name| {
            headings
                .iter()
                .filter(move |h| h.label.as_deref() == Some(*name))
                .map(|h| h.bounds_dp.y1 - h.bounds_dp.y0)
        })
        .collect()
}

#[test]
fn the_card_shows_the_standard_and_the_large_title() {
    let mut app = TestApp::from_config(phone(), alone);
    app.settle();
    let heights = title_heights(&mut app);
    assert_eq!(heights.len(), 3, "one standard and two large titles");
    assert!(
        heights[1] > heights[0],
        "the large title is taller: {heights:?}"
    );
    assert_eq!(heights[1], heights[2], "both large titles are Display");
    assert!(app.shows(&Finder::label("Search")) && app.shows(&Finder::label("More")));
}

#[test]
fn the_widgets_page_holds_the_card() {
    let mut app = TestApp::from_config(phone(), crate::control_states::section);
    app.settle();
    assert!(
        app.shows(&Finder::label("Search")),
        "the section builds the card"
    );
}
