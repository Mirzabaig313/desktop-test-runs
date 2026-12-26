//! The top bar's card shows the bar in both forms, and its icon buttons count their taps.

use accesskit::{Action, ActionRequest, Role, TreeId};
use framebind_test::{Finder, TestApp};

use crate::control_states::tests::card_app;

/// The card alone, in a column as the Widgets page holds it.
fn app() -> TestApp {
    card_app(super::top_bar_card, 3200)
}

/// The heights of the four bars' titles, in dp, top to bottom.
fn title_heights(app: &mut TestApp) -> Vec<f64> {
    let headings = app.nodes(&Finder::role(Role::Heading));
    ["Details", "Inbox", "Gallery"]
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
    let mut app = app();
    app.settle();
    let heights = title_heights(&mut app);
    assert_eq!(heights.len(), 4, "two standard and two large titles");
    assert_eq!(heights[0], heights[1], "both standard titles are Headline");
    assert!(
        heights[2] > heights[0],
        "the large title is taller: {heights:?}"
    );
    assert_eq!(heights[2], heights[3], "both large titles are Display");
    assert!(app.shows(&Finder::label("Search")) && app.shows(&Finder::label("More")));
}

/// Whether a node of the card, not an announcement, says `text`.
fn says(app: &mut TestApp, text: &str) -> bool {
    app.tree()
        .nodes
        .iter()
        .any(|(_, n)| n.live().is_none() && n.value() == Some(text))
}

/// The standard bar with a subtitle: its title is a heading, its subtitle a label, and the icon
/// buttons of both bars that have them are named buttons that count their taps in one line. Two
/// buttons are named "Search", one on each bar, so each is clicked by its node, as a screen
/// reader does.
#[test]
fn the_bar_buttons_act_and_count_in_one_line() {
    let mut app = app();
    app.settle();
    app.node(&Finder::label("Inbox").and_role(Role::Heading));
    assert!(says(&mut app, "3 unread"), "the subtitle");
    assert!(says(&mut app, "Bar buttons tapped: 0"), "the count at rest");
    let searches = app.nodes(&Finder::label("Search").and_role(Role::Button));
    assert_eq!(searches.len(), 2, "one Search on each bar with buttons");
    for search in searches {
        let clicked = app.app_mut().accessibility_action(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: search.id,
            data: None,
        });
        assert!(clicked, "a Search clicks");
        app.settle();
    }
    for name in ["Refresh", "More"] {
        app.accessibility_click(&Finder::label(name).and_role(Role::Button));
        app.settle();
    }
    assert!(
        says(&mut app, "Bar buttons tapped: 4"),
        "each button counts"
    );
}
