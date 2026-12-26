//! The gallery's lab root: which screen each case of `LabScreen` starts on.

use framebind_android::LabScreen;
use framebind_core::testing::instances;
use framebind_core::{BackEvent, View};
use framebind_gallery::{LabStart, Layout, gallery_with_looks};
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::{DEFAULT_LOOK, SOFT};

use crate::{lab_root, plain_gallery};

/// The text page's third paragraph, which is on screen at the page's top.
const TEXT_PAGE_LAST_PARAGRAPH: &str = "The third paragraph is short.";

/// A settled app on the lab root for `screen`.
fn started_on(screen: LabScreen) -> TestApp {
    let mut app = TestApp::new(|| lab_root(screen));
    app.settle();
    app
}

#[test]
fn the_https_case_starts_the_https_lab() {
    let mut app = started_on(LabScreen::Https);
    assert!(app.shows(&Finder::label("Send request")), "the HTTPS card");
    assert!(app.shows(&Finder::label("Run 32 MiB")), "the runs");
    app.assert_at_rest();
}

#[test]
fn open_images_opens_the_page() {
    let mut app = started_on(LabScreen::Images);
    assert!(app.shows(&Finder::label("Images")), "the page's title");
    assert!(app.shows(&Finder::label("Mountain by a lake")), "the hero");
    app.assert_at_rest();
}

#[test]
fn the_page_cases_open_their_pages() {
    for (screen, mark) in [
        (LabScreen::List, "Row 1"),
        (LabScreen::ListFlings, "Row 1"),
        (
            LabScreen::Text,
            "The quick brown fox jumps over the lazy dog.",
        ),
        (LabScreen::Fields, "Email"),
    ] {
        let mut app = started_on(screen);
        assert!(shows_text(&mut app, mark), "{screen:?}");
        app.assert_at_rest();
    }
}

#[test]
fn the_glass_weight_case_keeps_drawing_its_scene() {
    // The gallery's own test holds the 600 frames; the plain gallery rests long before a hundred.
    let mut app = TestApp::new(|| lab_root(LabScreen::GlassWeight));
    let drawn = (0..100).filter(|_| app.frame()).count();
    assert_eq!(drawn, 100);
}

#[test]
fn the_card_feed_case_starts_the_feed() {
    let mut app = started_on(LabScreen::CardFeed);
    assert!(app.shows(&Finder::label("Card 1")), "the feed's first card");
    // The feed keeps no timer at rest; S6's spinner does.
    assert_eq!(app.app().next_deadline_ns(), None);
}

#[test]
fn the_small_change_case_starts_s6() {
    let mut app = started_on(LabScreen::SmallChangeAtRest);
    assert!(app.shows(&Finder::label("Card 1")), "S6 is the feed too");
    assert!(
        app.app().next_deadline_ns().is_some(),
        "the spinner's timer"
    );
}

/// Whether a node of the tree reads exactly `line`, as its label or its value (a long text is
/// a value).
fn shows_text(app: &mut TestApp, line: &str) -> bool {
    let tree = app.tree();
    tree.nodes
        .iter()
        .any(|(_, n)| n.label() == Some(line) || n.value() == Some(line))
}

/// Taps the first node labelled `label` (the feed has an "Open" button on every card).
fn tap_first(app: &mut TestApp, label: &str) {
    let (x, y) = app.nodes(&Finder::label(label))[0].middle_dp();
    app.tap_at(x, y);
    app.settle();
}

/// System back, then the frames it takes to settle.
fn press_back(app: &mut TestApp) {
    assert!(app.app_mut().back(BackEvent::Invoked), "back is handled");
    app.settle();
}

#[test]
fn the_stacked_sheets_case_shows_the_sheet() {
    let mut app = started_on(LabScreen::StackedSheets);
    assert!(app.shows(&Finder::label("Sheet")), "the sheet's headline");
    assert!(app.shows(&Finder::label("Done")), "the sheet's button");
    assert!(app.shows(&Finder::label("Card 1")), "the feed under it");
    assert!(
        !app.shows(&Finder::label("Fixture dialog")),
        "dialog closed"
    );
    assert_eq!(app.app().next_deadline_ns(), None, "nothing runs at rest");
}

#[test]
fn done_opens_the_dialog_close_closes() {
    let mut app = started_on(LabScreen::StackedSheets);
    for round in 0..3 {
        tap_first(&mut app, "Done");
        assert!(
            app.shows(&Finder::label("Fixture dialog")),
            "Done opens the dialog in round {round}"
        );
        tap_first(&mut app, "Close");
        assert!(
            !app.shows(&Finder::label("Fixture dialog")),
            "Close closes the dialog in round {round}"
        );
        assert!(app.shows(&Finder::label("Done")), "the sheet stays shown");
    }
    assert_eq!(app.app().next_deadline_ns(), None, "back at rest");
}

#[test]
fn the_transition_case_starts_on_the_feed() {
    let mut app = started_on(LabScreen::Transition);
    assert!(app.shows(&Finder::label("Card 1")), "the feed's first card");
    assert!(app.shows(&Finder::label("Open")), "the cards' Open buttons");
    assert_eq!(app.app().next_deadline_ns(), None, "nothing runs at rest");
}

#[test]
fn open_pushes_the_text_page_back_pops() {
    let mut app = started_on(LabScreen::Transition);
    for round in 0..3 {
        tap_first(&mut app, "Open");
        assert!(
            !app.shows(&Finder::label("Card 1")),
            "the text page replaces the feed in round {round}"
        );
        assert!(
            shows_text(&mut app, TEXT_PAGE_LAST_PARAGRAPH),
            "the text page's top in round {round}"
        );
        press_back(&mut app);
        assert!(
            app.shows(&Finder::label("Card 1")),
            "back returns to the feed in round {round}"
        );
    }
    assert_eq!(app.app().next_deadline_ns(), None, "back at rest");
}

#[test]
fn the_blended_transition_case_starts_on_the_feed() {
    let mut app = started_on(LabScreen::TransitionBlendedDim);
    assert!(app.shows(&Finder::label("Card 1")), "the feed's first card");
    assert!(app.shows(&Finder::label("Open")), "the cards' Open buttons");
    assert_eq!(app.app().next_deadline_ns(), None, "nothing runs at rest");
}

#[test]
fn the_blended_transition_pushes_and_pops() {
    let mut app = started_on(LabScreen::TransitionBlendedDim);
    for round in 0..3 {
        tap_first(&mut app, "Open");
        assert!(
            shows_text(&mut app, TEXT_PAGE_LAST_PARAGRAPH),
            "the text page's top in round {round}"
        );
        press_back(&mut app);
        assert!(app.shows(&Finder::label("Card 1")), "round {round}");
    }
    assert_eq!(app.app().next_deadline_ns(), None, "back at rest");
}

/// How many translucent black quads the frames of the first "Open"'s push draw.
fn black_layers_during_a_push(screen: LabScreen) -> usize {
    let mut app = started_on(screen);
    let (x, y) = app.nodes(&Finder::label("Open"))[0].middle_dp();
    app.tap_at(x, y);
    let mut layers = 0;
    for _ in 0..120 {
        if !app.frame() {
            break;
        }
        layers += instances(app.scene())
            .quads
            .iter()
            .filter(|q| q.fill[..3] == [0.0; 3] && q.fill[3] > 0.0 && q.fill[3] < 1.0)
            .count();
    }
    layers
}

#[test]
fn only_the_blended_start_draws_a_black_layer() {
    assert_eq!(black_layers_during_a_push(LabScreen::Transition), 0);
    assert!(black_layers_during_a_push(LabScreen::TransitionBlendedDim) > 20);
}

/// Taps the sheet's "Done", then draws one frame: the dialog has begun to open.
fn open_the_dialog_one_frame(app: &mut TestApp) {
    let (x, y) = app.nodes(&Finder::label("Done"))[0].middle_dp();
    app.tap_at(x, y);
    app.frame();
}

#[test]
fn the_island_case_opens_the_island_dialog() {
    let mut app = started_on(LabScreen::IslandDialog);
    assert!(app.shows(&Finder::label("Done")), "the sheet's button");
    assert!(!app.shows(&Finder::label("Fixture dialog")), "closed");
    open_the_dialog_one_frame(&mut app);
    assert!(
        app.node(&Finder::label("Close")).disabled,
        "the island's action waits for its content"
    );
    app.settle();
    assert!(!app.node(&Finder::label("Close")).disabled, "shown");
    tap_first(&mut app, "Close");
    assert!(!app.shows(&Finder::label("Fixture dialog")), "Close closes");
    assert_eq!(app.app().next_deadline_ns(), None, "back at rest");
}

#[test]
fn the_stacked_sheets_case_keeps_the_platform_motion() {
    let mut app = started_on(LabScreen::StackedSheets);
    open_the_dialog_one_frame(&mut app);
    assert!(
        !app.node(&Finder::label("Close")).disabled,
        "the platform dialog's action is never held back"
    );
}

/// The fills of the app's last scene.
fn fills(app: &TestApp) -> Vec<[f32; 4]> {
    instances(app.scene())
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

/// The fills of the Lab page of `root`, with the Look switch's "Glass" button tapped when `glass`.
fn lab_fills(root: fn() -> Box<dyn View>, glass: bool) -> Vec<[f32; 4]> {
    // Tall, so every row of the home screen's Pages list is in the accessibility tree: a row
    // below the fold is not.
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
    fills(&app)
}

#[test]
fn the_plain_gallery_starts_with_soft() {
    let soft = || -> Box<dyn View> { Box::new(gallery_with_looks(SOFT, SOFT, Layout::Soft)) };
    let default_look = || -> Box<dyn View> {
        Box::new(gallery_with_looks(DEFAULT_LOOK, DEFAULT_LOOK, Layout::Soft))
    };
    let plain = || -> Box<dyn View> { Box::new(plain_gallery()) };
    assert_eq!(
        lab_fills(plain, false),
        lab_fills(soft, false),
        "the app starts with the Soft look"
    );
    assert_eq!(
        lab_fills(plain, false),
        lab_fills(default_look, false),
        "Soft is the framework's default look"
    );
    assert_ne!(
        lab_fills(plain, true),
        lab_fills(plain, false),
        "the Look switch's Glass button draws the Glass look"
    );
}

/// The lab root's start for each screen, and the same start the gallery gives with the default
/// look, which is Soft, and no Glass behind the Look switch.
const LAB_STARTS: [(LabScreen, LabStart); 6] = [
    (LabScreen::SmallChangeAtRest, LabStart::SmallChangeAtRest),
    (LabScreen::CardFeed, LabStart::CardFeed),
    (LabScreen::StackedSheets, LabStart::StackedSheets),
    (LabScreen::Transition, LabStart::Transition),
    (LabScreen::IslandDialog, LabStart::IslandDialog),
    (
        LabScreen::TransitionBlendedDim,
        LabStart::TransitionBlendedDim,
    ),
];

#[test]
fn every_lab_start_takes_soft_and_offers_glass() {
    // The lab frames draw the scene set's own colours, so the look shows once Back opens the Lab
    // page, where "Glass" installs the Glass look and the Glass layout. The framework's own start
    // has no Glass look, so its switch shows the Glass layout in the default look's colours: the
    // app's start is the one that offers the Glass look.
    for (screen, start) in LAB_STARTS {
        let mut soft = started_on(screen);
        let mut plain = TestApp::new(|| start.root());
        plain.settle();
        for app in [&mut soft, &mut plain] {
            assert!(app.app_mut().back(BackEvent::Invoked), "{screen:?}");
            app.settle();
        }
        assert_eq!(
            fills(&soft),
            fills(&plain),
            "{screen:?}: the start is Soft, the default look"
        );
        let before = fills(&soft);
        tap_first(&mut plain, "Glass");
        tap_first(&mut soft, "Glass");
        assert_ne!(
            fills(&soft),
            before,
            "{screen:?}: Glass changes the Lab page"
        );
        assert_ne!(
            fills(&soft),
            fills(&plain),
            "{screen:?}: the Glass look comes from the app's start"
        );
    }
}
