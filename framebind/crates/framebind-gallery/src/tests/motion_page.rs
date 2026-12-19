//! The Motion page's cards for the motion helpers: show and hide, the cross-fade and the animated
//! size. Each moves what it says it moves, with no jump, and the page asks for no frame after;
//! and the labels the device scripts tap on the gallery's pages are still there.

use accesskit::{Node, Role};
use framebind_core::{Density, View};
use framebind_test::{Finder, TestApp, TestAppConfig};

use super::{BAR_TOP_PX, SAFE, SCALE};
use crate::{Gallery, drawing, gallery, motion, probe, widgets};

/// The gallery's phone, which shows the top of a page.
const PHONE_PX: u32 = super::H;
/// A screen tall enough that a whole page is in the accessibility tree.
const TALL_PX: u32 = 40_000;

/// The line under the panel that "Show" shows, and the one under the text that "Grow" grows.
const BELOW_PANEL: &str = "The line below the panel";
const BELOW_TEXT: &str = "The line below the text";

/// The most of a whole motion that one frame may cover: the default spring covers about an
/// eighth at its fastest, and a jump covers more.
const MAX_STEP: f64 = 0.2;

/// The gallery with the page `screen` pushed and settled, on a screen `height_px` tall.
pub(super) fn page<V: View + 'static>(
    height_px: u32,
    screen: impl Fn(Gallery) -> V + 'static,
) -> TestApp {
    page_at(Density::Touch, height_px, screen)
}

/// [`page`] at `density`, which chooses the form the gallery is in before the page is pushed.
fn page_at<V: View + 'static>(
    density: Density,
    height_px: u32,
    screen: impl Fn(Gallery) -> V + 'static,
) -> TestApp {
    let config = TestAppConfig {
        height_px,
        safe_area: SAFE,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, gallery);
    app.app_mut().set_density(density);
    let g = probe().expect("the root builds the gallery");
    app.update(move || g.nav.push(move || screen(g)));
    app.settle();
    app
}

/// Every text on screen that reads `line`: a text's words are its node's value.
pub(super) fn lines(app: &mut TestApp, line: &str) -> Vec<Node> {
    app.tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Label && n.value() == Some(line))
        .map(|(_, n)| n.clone())
        .collect()
}

/// The button named `name`.
pub(super) fn button(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Button)
}

/// The top edge of the one text that reads `line`, in dp.
fn top_of(app: &mut TestApp, line: &str) -> f64 {
    let found = lines(app, line);
    assert_eq!(found.len(), 1, "one {line:?}");
    found[0].bounds().expect("a text with bounds").y0
}

/// Clicks `name` and draws until nothing moves: the top of `line` before the click and after each
/// frame.
fn tops_after(app: &mut TestApp, name: &str, line: &str) -> Vec<f64> {
    let mut tops = vec![top_of(app, line)];
    app.accessibility_click(&button(name));
    while app.frame() {
        tops.push(top_of(app, line));
        assert!(tops.len() < 120, "{name}: still moving after 2 s");
    }
    tops
}

/// Checks that `tops` goes one way from its first to its last value, with no jump; how far, in dp.
fn glide(tops: &[f64]) -> f64 {
    let distance = tops[tops.len() - 1] - tops[0];
    assert!(distance.abs() > 10.0, "it moves: {tops:?}");
    for pair in tops.windows(2) {
        let step = (pair[1] - pair[0]) / distance;
        assert!((-1e-3..MAX_STEP).contains(&step), "no jump: {tops:?}");
    }
    distance
}

#[test]
fn motion_page_shows_the_helpers() {
    let mut app = page(TALL_PX, motion::screen);
    for title in ["Show and hide", "Cross-fade", "Animated size"] {
        assert!(app.shows(&Finder::label(title).and_role(Role::Heading)));
    }
    for name in ["Show", "Next", "Grow"] {
        assert_eq!(app.nodes(&button(name)).len(), 1, "{name}");
    }
    assert!(lines(&mut app, motion::DETAILS.0).is_empty(), "hidden");
    assert_eq!(lines(&mut app, motion::PANELS[0].1).len(), 1, "the first");
    assert_eq!(lines(&mut app, motion::SHORT_TEXT).len(), 1, "short");
}

#[test]
fn the_last_motion_card_scrolls_into_view() {
    let mut app = page(PHONE_PX, motion::screen);
    let x = super::W as f32 / SCALE / 2.0;
    for _ in 0..6 {
        app.drag((x, 600.0), (x, 200.0), 8);
        app.settle();
    }
    let below = lines(&mut app, BELOW_TEXT);
    let bottom = below[0].bounds().expect("bounds").y1;
    assert!(
        bottom < f64::from(BAR_TOP_PX / SCALE),
        "above the bar: {bottom}"
    );
}

#[test]
fn show_and_hide_moves_what_lies_below() {
    let mut app = page(TALL_PX, motion::screen);
    let next_card = app.node(&button("Next")).bounds_dp.y0;
    let down = glide(&tops_after(&mut app, "Show", BELOW_PANEL));
    assert!(down > 0.0);
    assert_eq!(lines(&mut app, motion::DETAILS.0).len(), 1, "shown");
    let moved = app.node(&button("Next")).bounds_dp.y0 - next_card;
    assert!((moved - down).abs() < 0.01, "the next card moves along");

    let up = glide(&tops_after(&mut app, "Show", BELOW_PANEL));
    assert!((up + down).abs() < 0.01, "back where it was");
    assert!(lines(&mut app, motion::DETAILS.0).is_empty(), "gone");
}

#[test]
fn cross_fade_goes_round_its_panels() {
    let mut app = page(TALL_PX, motion::screen);
    let count = motion::PANELS.len();
    for shown in 0..count {
        let next = (shown + 1) % count;
        let (old, new) = (motion::PANELS[shown].1, motion::PANELS[next].1);
        assert_eq!(lines(&mut app, old).len(), 1, "{old}");
        app.accessibility_click(&button("Next"));
        app.frames(6);
        for panel in [old, new] {
            assert_eq!(lines(&mut app, panel).len(), 1, "{panel} in the fade");
        }
        app.settle();
        assert!(lines(&mut app, old).is_empty(), "{old} has gone");
        let status = format!("panel {} of {count}", next + 1);
        assert_eq!(lines(&mut app, &status).len(), 1, "{status}");
    }
    assert_eq!(lines(&mut app, motion::PANELS[0].1).len(), 1, "round");
}

#[test]
fn animated_size_grows_and_shrinks() {
    let mut app = page(TALL_PX, motion::screen);
    let down = glide(&tops_after(&mut app, "Grow", BELOW_TEXT));
    assert!(down > 0.0);
    assert_eq!(lines(&mut app, motion::LONG_TEXT).len(), 1, "long");
    let up = glide(&tops_after(&mut app, "Grow", BELOW_TEXT));
    assert!((up + down).abs() < 0.01, "back where it was");
    assert_eq!(lines(&mut app, motion::SHORT_TEXT).len(), 1, "short");
}

#[test]
fn reduce_motion_takes_each_change_at_once() {
    let mut app = page(TALL_PX, motion::screen);
    app.app_mut().set_reduce_motion(true);
    app.settle();
    for (name, line) in [("Show", BELOW_PANEL), ("Grow", BELOW_TEXT)] {
        for _ in 0..2 {
            let tops = tops_after(&mut app, name, line);
            assert!((tops[1] - tops[0]).abs() > 10.0, "{name}: {tops:?}");
            assert!(tops[2..].iter().all(|top| *top == tops[1]), "{name}");
            assert!(tops.len() <= 3, "{name} draws no motion: {tops:?}");
        }
    }
    app.accessibility_click(&button("Next"));
    app.frames(2);
    assert!(lines(&mut app, motion::PANELS[0].1).is_empty());
    assert_eq!(lines(&mut app, motion::PANELS[1].1).len(), 1);
    app.assert_at_rest();
}

/// In the Compact density, the desktop's, each new card still does what its button says.
#[test]
fn the_new_cards_work_at_compact_density() {
    let mut app = page_at(Density::Compact, TALL_PX, motion::screen);
    assert!(glide(&tops_after(&mut app, "Show", BELOW_PANEL)) > 0.0);
    assert!(glide(&tops_after(&mut app, "Grow", BELOW_TEXT)) > 0.0);
    app.accessibility_click(&button("Next"));
    app.settle();
    assert_eq!(lines(&mut app, motion::PANELS[1].1).len(), 1);
    app.assert_steady();

    let mut app = page_at(Density::Compact, TALL_PX, widgets::screen);
    app.accessibility_click(&button("Change first"));
    app.settle();
    assert_eq!(lines(&mut app, "Value 2").len(), 1, "the first panel");
    assert_eq!(lines(&mut app, "Value 10").len(), 1, "the second stays");
}

#[test]
fn motion_page_at_rest_wants_no_frame() {
    let mut app = page(TALL_PX, motion::screen);
    app.assert_steady();
    for name in ["Toggle", "Run", "Show", "Next", "Grow"] {
        for _ in 0..2 {
            app.accessibility_click(&button(name));
            app.settle();
            app.assert_steady();
        }
    }
}

/// The labels `scripts/compare.sh` finds on a page as it opens are each on screen once, above the
/// tab bar, without a scroll.
#[test]
fn the_existing_labels_stay() {
    let check = |mut app: TestApp, labels: &[&str]| {
        for label in labels {
            let found = app.node(&button(label)).bounds_dp;
            assert!(
                found.y1 < f64::from(BAR_TOP_PX / SCALE),
                "{label}: {found:?}"
            );
        }
    };
    check(page(PHONE_PX, motion::screen), &["Toggle", "Run"]);
    check(page(PHONE_PX, drawing::screen), &["New data"]);
    let widgets = [
        "Add",
        "Edit",
        "Delete",
        "Step",
        "Spinner",
        "Unknown",
        "Open dialog",
        "Show snackbar",
    ];
    check(page(PHONE_PX, widgets::screen), &widgets);
}
