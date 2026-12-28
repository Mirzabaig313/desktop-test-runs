//! The gallery started on a frame of the Lab page ([`LabStart`]).

use accesskit::{Action, Role};
use framebind_core::{App, BackEvent};
use framebind_test::heap;

use super::{act, click, frame_label, holding, shows_chooser, tree};
use crate::lab::REPORT_WAIT_MS;
use crate::scene_set::SceneId;
use crate::tab_form::Tab;
use crate::tests::{
    FRAME_NS, H, SAFE, W, app_on, drag_app, navigator_depth, painter, phone, settle_app,
};
use crate::{LabStart, probe};

/// The gallery started on `start`, and its clock.
fn opened(start: LabStart) -> (App, i64) {
    (app_on(|| start.root(), painter(), W, H, SAFE), 0)
}

fn depth(app: &mut App) -> usize {
    let nav = probe().expect("the shell is built").nav;
    navigator_depth(app, nav)
}

fn assert_lab_tab(app: &mut App) {
    let g = probe().expect("the shell is built");
    assert_eq!(app.update(|| g.navigation.tab()), Tab::Lab, "the Lab tab");
    assert_eq!(depth(app), 1, "the Lab page is the tab's root");
}

#[test]
fn it_starts_on_the_s6_resting_frame() {
    let (mut app, mut now) = opened(LabStart::SmallChangeAtRest);
    let shown = settle_app(&mut app, &mut now);
    let u = tree(&mut app);
    assert!(holding(&u, "Choose a frame").is_empty(), "no Lab page");
    assert!(holding(&u, "Gallery").is_empty(), "no home page");
    // The same scene as from the Lab page's button.
    let mut p = super::lab();
    click(&mut p, &frame_label(SceneId::SmallChange, 0));
    let routed = p.settle();
    assert_ne!(shown.instance_counts(), [0; 7], "S6 fills the surface");
    assert_eq!(shown.instance_counts(), routed.instance_counts());
}

#[test]
fn back_from_it_opens_the_lab_page() {
    let (mut app, mut now) = opened(LabStart::SmallChangeAtRest);
    settle_app(&mut app, &mut now);
    assert!(app.can_go_back());
    assert!(app.back(BackEvent::Invoked));
    settle_app(&mut app, &mut now);
    assert_lab_tab(&mut app);
    let u = tree(&mut app);
    assert!(!holding(&u, "Choose a frame").is_empty());
    // A run of 20 frames, not the S6 sequence.
    assert!(!holding(&u, "Last run, S6 Small change: at rest").is_empty());
    assert!(!holding(&u, "No sequence yet").is_empty());
    assert!(app.back(BackEvent::Invoked));
    settle_app(&mut app, &mut now);
    assert_eq!(depth(&mut app), 1, "Back goes on to Home");
}

#[test]
fn at_rest_it_allocates_nothing_and_idles() {
    let (mut app, mut now) = opened(LabStart::SmallChangeAtRest);
    settle_app(&mut app, &mut now);
    // `settle_app` keeps its scenes, so a few frames that give theirs back fill the scene pool.
    for _ in 0..24 {
        now += FRAME_NS;
        if let Some(frame) = app.frame(now) {
            app.recycle_scene(frame.scene);
        }
    }
    let mut drawn = 0;
    for vsync in 0..60 {
        let deadline = app.next_deadline_ns().expect("the spinner keeps a timer");
        now += FRAME_NS;
        let (frame, ops) = heap::count(|| app.frame(now));
        assert_eq!(ops, 0, "heap operations in vsync {vsync}");
        // A frame comes only at the spinner's deadline.
        assert_eq!(frame.is_some(), deadline <= now, "vsync {vsync}");
        if let Some(frame) = frame {
            drawn += 1;
            app.recycle_scene(frame.scene);
        }
    }
    assert!(
        (7..=8).contains(&drawn),
        "{drawn} spinner steps in a second"
    );
}

#[test]
fn the_glass_weight_start_draws_long_enough_then_rests() {
    let (mut app, mut now) = opened(LabStart::GlassWeight);
    let mut drawn = 0;
    let mut frame_at = |app: &mut App| {
        now += FRAME_NS;
        let (frame, ops) = heap::count(|| app.frame(now));
        let drawn = frame.is_some();
        if let Some(frame) = frame {
            assert_eq!(frame.scene.instance_counts()[1], 1, "one glass surface");
            app.recycle_scene(frame.scene);
        }
        (drawn, ops)
    };
    // Fills the scene pool.
    for _ in 0..10 {
        drawn += u32::from(frame_at(&mut app).0);
    }
    // Five seconds at 120 Hz.
    while drawn < 600 {
        let (shown, ops) = frame_at(&mut app);
        assert!(shown, "frame {drawn}: the scene keeps drawing");
        assert_eq!(ops, 0, "heap operations in frame {drawn}");
        drawn += 1;
    }
    // It then waits for one report at most.
    let wait_frames = i64::from(REPORT_WAIT_MS) * 1_000_000 / FRAME_NS;
    for _ in 0..wait_frames + 5 {
        frame_at(&mut app);
    }
    assert_idle_for_a_second(&mut app, &mut now, "after the run");
    // From the Lab page, the same scene still runs 20 frames.
    let mut p = super::lab();
    click(&mut p, "Calibration: glass: full surface");
    let short = (0..400).filter(|_| p.frame().is_some()).count() as i64;
    assert!(short <= 20 + wait_frames + 10, "{short} frames");
}

#[test]
fn the_plain_gallery_starts_at_home() {
    let mut p = phone();
    p.settle();
    assert_eq!(p.depth(), 1);
    let u = tree(&mut p.app);
    assert!(!holding(&u, "Gallery").is_empty(), "the home screen");
    assert!(!shows_chooser(&mut p), "no Lab page");
}

/// The scroll position and range of the tree's one scroll view, in dp.
fn feed_scroll(app: &mut App) -> (f64, f64) {
    let u = tree(app);
    let views: Vec<_> = u
        .nodes
        .iter()
        .filter_map(|(_, n)| n.scroll_y().zip(n.scroll_y_max()))
        .collect();
    assert_eq!(views.len(), 1, "one scroll view: {views:?}");
    views[0]
}

/// A quick flick over half the screen.
fn flick_up(app: &mut App, now: &mut i64) {
    let x = W as f32 / 2.0;
    drag_app(app, now, (x, H as f32 * 0.8), (x, H as f32 * 0.3), 4, 8);
}

fn assert_idle_for_a_second(app: &mut App, now: &mut i64, what: &str) {
    assert_eq!(app.next_deadline_ns(), None, "{what}: no timer");
    for vsync in 0..60 {
        *now += FRAME_NS;
        let (frame, ops) = heap::count(|| app.frame(*now));
        assert!(frame.is_none(), "{what}: a frame in vsync {vsync}");
        assert_eq!(ops, 0, "{what}: heap operations in vsync {vsync}");
    }
}

#[test]
fn it_starts_on_the_card_feed_top() {
    let (mut app, mut now) = opened(LabStart::CardFeed);
    let shown = settle_app(&mut app, &mut now);
    let u = tree(&mut app);
    assert!(!holding(&u, "Card 1").is_empty(), "the feed's first card");
    assert!(holding(&u, "Choose a frame").is_empty(), "no Lab page");
    assert!(holding(&u, "Gallery").is_empty(), "no home page");
    assert_eq!(feed_scroll(&mut app).0, 0.0, "at its top");
    // The same scene as from the Lab page's button.
    let mut p = super::lab();
    click(&mut p, &frame_label(SceneId::CardFeed, 0));
    let routed = p.settle();
    assert_ne!(shown.instance_counts(), [0; 7], "S2 fills the surface");
    assert_eq!(shown.instance_counts(), routed.instance_counts());
}

#[test]
fn a_fling_scrolls_the_feed_and_it_settles() {
    let (mut app, mut now) = opened(LabStart::CardFeed);
    settle_app(&mut app, &mut now);
    let (top, range) = feed_scroll(&mut app);
    assert_eq!(top, 0.0);
    assert!(range > 1_000.0, "the feed has room to scroll: {range}");

    flick_up(&mut app, &mut now);
    let lifted = feed_scroll(&mut app).0;
    assert!(lifted > 100.0, "the finger moved it: {lifted}");
    settle_app(&mut app, &mut now);
    let settled = feed_scroll(&mut app).0;
    assert!(
        settled > lifted + 100.0,
        "{lifted} at the lift, {settled} after"
    );
    assert!(settled <= range, "inside its range: {settled} of {range}");

    let x = W as f32 / 2.0;
    drag_app(
        &mut app,
        &mut now,
        (x, H as f32 * 0.3),
        (x, H as f32 * 0.8),
        4,
        8,
    );
    settle_app(&mut app, &mut now);
    assert!(feed_scroll(&mut app).0 < settled, "scrolled back");
    assert_idle_for_a_second(&mut app, &mut now, "after the flings");
}

#[test]
fn back_from_the_feed_opens_the_lab_page() {
    let (mut app, mut now) = opened(LabStart::CardFeed);
    settle_app(&mut app, &mut now);
    flick_up(&mut app, &mut now);
    settle_app(&mut app, &mut now);
    assert!(app.can_go_back());
    assert!(app.back(BackEvent::Invoked));
    settle_app(&mut app, &mut now);
    assert_lab_tab(&mut app);
    let u = tree(&mut app);
    assert!(!holding(&u, "Choose a frame").is_empty());
    assert!(!holding(&u, "Last run, S2 Card feed: top").is_empty());
    assert!(app.back(BackEvent::Invoked));
    settle_app(&mut app, &mut now);
    assert_eq!(depth(&mut app), 1, "Back goes on to Home");
}

#[test]
fn at_rest_the_feed_allocates_nothing_and_idles() {
    let (mut app, mut now) = opened(LabStart::CardFeed);
    settle_app(&mut app, &mut now);
    let u = tree(&mut app);
    assert!(!holding(&u, "Card 1").is_empty(), "the feed is shown");
    assert_idle_for_a_second(&mut app, &mut now, "at the top");
}

/// False when there is no such button or the click is refused.
fn click_first(app: &mut App, now: &mut i64, label: &str) -> bool {
    let u = tree(app);
    let named = |(_, n): &&(accesskit::NodeId, accesskit::Node)| {
        n.role() == Role::Button && n.label() == Some(label)
    };
    let Some((id, _)) = u.nodes.iter().find(named) else {
        return false;
    };
    let clicked = act(app, *id, Action::Click);
    settle_app(app, now);
    clicked
}

fn has(app: &mut App, needle: &str) -> bool {
    !holding(&tree(app), needle).is_empty()
}

const SHEET_LINE: &str = "An opaque sheet over";
const DIALOG_LINE: &str = "A dialog over the sheet";
const TEXT_PAGE_LINE: &str = "The third paragraph is short.";

#[test]
fn it_starts_on_the_s3_sheet_frame() {
    let (mut app, mut now) = opened(LabStart::StackedSheets);
    let shown = settle_app(&mut app, &mut now);
    assert!(has(&mut app, SHEET_LINE), "the sheet is shown");
    assert!(has(&mut app, "Card 1"), "the feed is under it");
    assert!(!has(&mut app, DIALOG_LINE), "the dialog is closed");
    assert!(!has(&mut app, "Choose a frame"), "no Lab page");
    assert!(!has(&mut app, "Gallery"), "no home page");
    // The same scene as from the Lab page's button.
    let mut p = super::lab();
    click(&mut p, &frame_label(SceneId::StackedSheets, 1));
    let routed = p.settle();
    assert_ne!(shown.instance_counts(), [0; 7], "S3 fills the surface");
    assert_eq!(shown.instance_counts(), routed.instance_counts());
}

#[test]
fn s3_done_opens_the_dialog_close_shuts() {
    let (mut app, mut now) = opened(LabStart::StackedSheets);
    settle_app(&mut app, &mut now);
    for round in 0..3 {
        assert!(click_first(&mut app, &mut now, "Done"), "round {round}");
        assert!(has(&mut app, DIALOG_LINE), "Done opens it in round {round}");
        assert!(click_first(&mut app, &mut now, "Close"), "round {round}");
        assert!(
            !has(&mut app, DIALOG_LINE),
            "Close shuts it in round {round}"
        );
        assert!(
            has(&mut app, SHEET_LINE),
            "the sheet stays in round {round}"
        );
    }
    assert_idle_for_a_second(&mut app, &mut now, "after the dialog's rounds");
}

#[test]
fn s3_back_closes_the_dialog_then_leaves() {
    let (mut app, mut now) = opened(LabStart::StackedSheets);
    settle_app(&mut app, &mut now);
    assert!(click_first(&mut app, &mut now, "Done"));
    assert!(app.back(BackEvent::Invoked));
    settle_app(&mut app, &mut now);
    assert!(
        !has(&mut app, DIALOG_LINE),
        "the first Back closes the dialog"
    );
    assert!(has(&mut app, SHEET_LINE), "and stays on the scene");
    assert!(app.back(BackEvent::Invoked));
    settle_app(&mut app, &mut now);
    assert_lab_tab(&mut app);
    assert!(has(&mut app, "Choose a frame"));
    assert!(has(&mut app, "Last run, S3 Stacked sheets: sheet"));
}

#[test]
fn at_rest_the_s3_sheet_idles() {
    let (mut app, mut now) = opened(LabStart::StackedSheets);
    settle_app(&mut app, &mut now);
    assert_idle_for_a_second(&mut app, &mut now, "with the sheet shown");
}

#[test]
fn it_starts_on_the_s7_feed() {
    let (mut app, mut now) = opened(LabStart::Transition);
    let shown = settle_app(&mut app, &mut now);
    assert!(has(&mut app, "Card 1"), "the feed's first card");
    assert!(
        !has(&mut app, TEXT_PAGE_LINE),
        "the text page is not pushed"
    );
    assert!(!has(&mut app, "Choose a frame"), "no Lab page");
    assert!(!has(&mut app, "Gallery"), "no home page");
    assert_eq!(feed_scroll(&mut app).0, 0.0, "at its top");
    // The same scene as from the Lab page's button.
    let mut p = super::lab();
    click(&mut p, &frame_label(SceneId::Transition, 0));
    let routed = p.settle();
    assert_ne!(shown.instance_counts(), [0; 7], "S7 fills the surface");
    assert_eq!(shown.instance_counts(), routed.instance_counts());
}

#[test]
fn s7_open_pushes_the_text_page_back_pops() {
    let (mut app, mut now) = opened(LabStart::Transition);
    settle_app(&mut app, &mut now);
    for round in 0..3 {
        assert!(click_first(&mut app, &mut now, "Open"), "round {round}");
        assert!(has(&mut app, TEXT_PAGE_LINE), "pushed in round {round}");
        assert!(
            !has(&mut app, "Card 1"),
            "the feed is gone in round {round}"
        );
        assert!(app.back(BackEvent::Invoked), "round {round}");
        settle_app(&mut app, &mut now);
        assert!(has(&mut app, "Card 1"), "popped in round {round}");
        assert!(!has(&mut app, TEXT_PAGE_LINE), "round {round}");
        assert!(
            !has(&mut app, "Choose a frame"),
            "still on S7, round {round}"
        );
    }
    assert_idle_for_a_second(&mut app, &mut now, "after the pushes");
}

#[test]
fn blended_s7_start_has_the_s7_feed_and_flow() {
    let (mut app, mut now) = opened(LabStart::TransitionBlendedDim);
    let shown = settle_app(&mut app, &mut now);
    assert!(has(&mut app, "Card 1"), "the feed's first card");
    assert!(!has(&mut app, "Choose a frame"), "no Lab page");
    // The dim only shows once a screen is pushed.
    let (mut plain, mut plain_now) = opened(LabStart::Transition);
    let plain_shown = settle_app(&mut plain, &mut plain_now);
    assert_eq!(shown.instance_counts(), plain_shown.instance_counts());
    for round in 0..2 {
        assert!(click_first(&mut app, &mut now, "Open"), "round {round}");
        assert!(has(&mut app, TEXT_PAGE_LINE), "pushed in round {round}");
        assert!(app.back(BackEvent::Invoked), "round {round}");
        settle_app(&mut app, &mut now);
        assert!(has(&mut app, "Card 1"), "popped in round {round}");
    }
    assert_idle_for_a_second(&mut app, &mut now, "after the pushes");
}

#[test]
fn s7_back_from_the_feed_opens_lab() {
    let (mut app, mut now) = opened(LabStart::Transition);
    settle_app(&mut app, &mut now);
    assert!(click_first(&mut app, &mut now, "Open"));
    assert!(app.back(BackEvent::Invoked));
    settle_app(&mut app, &mut now);
    assert!(app.back(BackEvent::Invoked));
    settle_app(&mut app, &mut now);
    assert_lab_tab(&mut app);
    assert!(has(&mut app, "Last run, S7 Transition: feed"));
}

#[test]
fn at_rest_the_s7_feed_idles() {
    let (mut app, mut now) = opened(LabStart::Transition);
    settle_app(&mut app, &mut now);
    assert_idle_for_a_second(&mut app, &mut now, "on the feed");
}

#[test]
fn the_lab_page_s3_s7_have_no_handlers() {
    let mut p = super::lab();
    click(&mut p, &frame_label(SceneId::StackedSheets, 1));
    assert!(!click_first(&mut p.app, &mut p.now, "Done"), "no handler");
    assert!(!has(&mut p.app, DIALOG_LINE), "the dialog stays closed");
    assert!(app_back_to_lab(&mut p));
    click(&mut p, &frame_label(SceneId::Transition, 0));
    assert!(!click_first(&mut p.app, &mut p.now, "Open"), "no handler");
    assert!(!has(&mut p.app, TEXT_PAGE_LINE), "nothing is pushed");
}

fn app_back_to_lab(p: &mut super::Phone) -> bool {
    let handled = p.app.back(BackEvent::Invoked);
    p.settle();
    super::refresh(p);
    handled && shows_chooser(p)
}
