//! The lab page: the scene set on the phone, the frame report's numbers and the run of 20
//! frames. It is driven through the accessibility tree, as a service would, so a scene frame is
//! chosen by its button's name.

use accesskit::{Action, Role, TreeUpdate};
use framebind_core::testing::{self, AppCounts};
use framebind_core::{BackEvent, ClassCost, FrameReport, Key, KeyEvent, Modifiers, Scene};
use framebind_widgets::default_theme;

use super::accessibility::{act, holding, one, tree};
use super::scene_set::Shown;
use super::{FRAME_NS, H, Phone, SCALE, W, phone, quads, settle_app_with_clear};
use crate::lab::{REPORT_WAIT_MS, RUN_FRAMES};
use crate::scene_set::{Calibration, Config, SceneId, Step, Timer};
use crate::tab_form::Tab;

mod dialog_frame;
mod look;
mod open;
mod rows;
mod sequence;
mod stats_line;

/// The Lab row's place in the Pages list.
const LAB_PAGE: usize = 9;

/// A phone with the lab page open.
fn lab() -> Phone {
    let mut p = phone();
    p.open(LAB_PAGE);
    p.settle();
    p
}

/// The name of the button that shows `frame` of `id`.
pub(super) fn frame_label(id: SceneId, frame: usize) -> String {
    format!("{}: {}", id.name(), id.frames()[frame].name)
}

/// The first scroller of `u` that offers `action`.
fn scroller(u: &TreeUpdate, action: Action) -> Option<accesskit::NodeId> {
    let found = u.nodes.iter().find(|(_, n)| n.supports_action(action));
    found.map(|(id, _)| *id)
}

/// Clicks the button, radio, tab or list row named `label`, as a service does, without settling.
/// A control of the list that is out of the tree is reached by scrolling the list, down first and
/// then up.
fn press(p: &mut Phone, label: &str) {
    press_role(
        p,
        label,
        &[Role::Button, Role::RadioButton, Role::Tab, Role::ListItem],
    );
}

/// [`press`] for a node of one of `roles` only.
fn press_role(p: &mut Phone, label: &str, roles: &[Role]) {
    for direction in [Action::ScrollDown, Action::ScrollUp] {
        loop {
            let u = tree(&mut p.app);
            let named = |(_, n): &&(accesskit::NodeId, accesskit::Node)| {
                roles.contains(&n.role()) && n.label() == Some(label)
            };
            if let Some((id, _)) = u.nodes.iter().find(named) {
                assert!(act(&mut p.app, *id, Action::Click), "{label}: clicks");
                return;
            }
            let Some(list) = scroller(&u, direction) else {
                break;
            };
            if !act(&mut p.app, list, direction) {
                break;
            }
            p.settle();
        }
    }
    panic!("no node named {label:?} of {roles:?}");
}

/// [`press`], then frames until the app rests: a frame of a scene runs its 20 frames and waits
/// for a report first.
pub(super) fn click(p: &mut Phone, label: &str) {
    press(p, label);
    p.settle();
}

/// The page's scroll view at its top.
pub(super) fn scroll_to_top(p: &mut Phone) {
    loop {
        let u = tree(&mut p.app);
        let Some(list) = scroller(&u, Action::ScrollUp) else {
            return;
        };
        if !act(&mut p.app, list, Action::ScrollUp) {
            return;
        }
        p.settle();
    }
}

/// The tree of the list as it scrolls forward a page at a time, from where it is to its end.
fn list_pages(p: &mut Phone) -> Vec<TreeUpdate> {
    let mut trees = vec![tree(&mut p.app)];
    for _ in 0..30 {
        let last = trees.last().expect("one at least");
        let Some(list) = scroller(last, Action::ScrollDown) else {
            break;
        };
        if !act(&mut p.app, list, Action::ScrollDown) {
            break;
        }
        p.settle();
        trees.push(tree(&mut p.app));
    }
    trees
}

/// The text of the one label that holds `needle`.
fn line(u: &TreeUpdate, needle: &str) -> String {
    let found = holding(u, needle);
    assert_eq!(found.len(), 1, "one line holds {needle:?}");
    let (_, node) = u
        .nodes
        .iter()
        .find(|(id, _)| *id == found[0])
        .expect("node");
    node.value().or(node.label()).expect("text").to_owned()
}

fn run_counter(p: &mut Phone) -> String {
    line(&tree(&mut p.app), "Frames run")
}

/// Whether the lab page shows the list of frames: its prompt is on the page.
fn shows_chooser(p: &mut Phone) -> bool {
    !holding(&tree(&mut p.app), "Choose a frame").is_empty()
}

/// Leaving a scene builds a new navigator: the phone's handle must follow.
fn refresh(p: &mut Phone) {
    p.g = crate::probe().expect("the gallery's shell is built");
}

/// Everything a scene hands the renderer except atlas coordinates, which depend on what the
/// app drew before it: its instances' boxes and clips, and its batches.
fn geometry(scene: &Scene) -> String {
    let i = testing::instances(scene);
    let glyphs: Vec<_> = i.glyphs.iter().map(|g| (g.bounds, g.clip)).collect();
    let colored: Vec<_> = i.color_glyphs.iter().map(|g| (g.bounds, g.clip)).collect();
    format!(
        "{:?} {:?} {:?} {glyphs:?} {colored:?} {:?}",
        i.shadows,
        i.quads,
        i.lines,
        scene.batches()
    )
}

/// How many presses of system Back it takes to get from `frame` of `id` to the lab page: an
/// open dialog and a page the transition pushed are closed first.
fn presses_to_lab(id: SceneId, frame: usize) -> u32 {
    let name = id.frames()[frame].name;
    match id {
        SceneId::StackedSheets if name == "dialog" => 2,
        // Both frames open the dialog: a Back closes it, a second leaves the scene.
        SceneId::IslandDialog => 2,
        SceneId::Transition if name != "feed" => 2,
        _ => 1,
    }
}

/// Presses Back from `frame` of `id` as often as it takes and checks where each press lands:
/// the same scene until the last, then the lab page.
fn leave(p: &mut Phone, id: SceneId, frame: usize) {
    let label = frame_label(id, frame);
    let presses = presses_to_lab(id, frame);
    for press in 1..=presses {
        assert!(p.app.can_go_back(), "{label}: back is on at press {press}");
        assert!(p.app.back(BackEvent::Invoked), "{label}: press {press}");
        p.settle();
        let last = press == presses;
        assert_eq!(shows_chooser(p), last, "{label}: after press {press}");
    }
    refresh(p);
    // A frame on the whole surface gives the shell back with the Lab tab shown. S1 is the List
    // page pushed on the navigator the Lab page was opened on (the home screen's here), so
    // Back pops it and leaves the Lab page where it was.
    let (depth, tab) = if id == SceneId::List {
        (2, Tab::Home)
    } else {
        (1, Tab::Lab)
    };
    assert_eq!(p.depth(), depth, "{label}: Back lands on the lab page");
    assert_eq!(p.app.update(|| p.g.navigation.tab()), tab, "{label}");
}

/// Taps "Run 20 frames" and draws frames, a vsync apart, until none is wanted; how many were
/// drawn. `each` runs after each frame, with its number. A run waits for a report for up to
/// [`REPORT_WAIT_MS`] after its 20 frames.
fn run_frames(p: &mut Phone, mut each: impl FnMut(&mut Phone, u32)) -> u32 {
    let u = tree(&mut p.app);
    let run = one(&u, Role::Button, "Run 20 frames");
    assert!(act(&mut p.app, run, Action::Click));
    let wait_frames = REPORT_WAIT_MS as i64 * 1_000_000 / FRAME_NS + 2;
    let mut drawn = 0;
    while p.frame().is_some() {
        drawn += 1;
        assert!(
            i64::from(drawn) <= i64::from(RUN_FRAMES) + wait_frames,
            "the run stops"
        );
        each(p, drawn);
    }
    drawn
}

/// A frame at rest: none is wanted a vsync later, and a timer is pending only where the lab
/// shows a scene with one (the caret and the spinner; a held back is the host's).
fn assert_at_rest(p: &mut Phone, what: &str, expect_timer: bool) {
    let deadline = p.app.next_deadline_ns();
    assert_eq!(
        deadline.is_some(),
        expect_timer,
        "{what}: timer {deadline:?}"
    );
    p.now += FRAME_NS;
    // A timer that falls due within this vsync (the spinner's grid line) draws its frame.
    if deadline.is_none_or(|due| due > p.now) {
        assert!(p.app.frame(p.now).is_none(), "{what}: no frame at rest");
    }
}

#[test]
fn the_lab_page_lists_every_scene_frame() {
    let mut p = phone();
    p.settle();
    p.open(LAB_PAGE);
    assert_eq!(p.depth(), 2);
    // The list scrolls: each page of it is in the tree while it shows.
    let (mut buttons, mut rows) = (Vec::new(), Vec::new());
    for u in list_pages(&mut p) {
        for (_, n) in u.nodes.iter() {
            let found = match n.role() {
                Role::Button | Role::RadioButton | Role::Tab => &mut buttons,
                Role::ListItem => &mut rows,
                _ => continue,
            };
            found.push(n.label().expect("named").to_owned());
        }
    }
    for found in [&mut buttons, &mut rows] {
        found.sort();
        found.dedup();
    }
    let mut expected_buttons = vec![
        "Back".to_owned(),
        "Run 20 frames".to_owned(),
        "Run S6 × 30".to_owned(),
        "Glass".to_owned(),
        "Soft".to_owned(),
        // The tab bar's four tabs.
        "Home".to_owned(),
        "Pages".to_owned(),
        "Fields".to_owned(),
        "Lab".to_owned(),
    ];
    expected_buttons.sort();
    assert_eq!(buttons, expected_buttons, "the buttons, and nothing else");
    // The frames are rows of lists, and the report's numbers are the Frame list's rows.
    let mut expected_rows: Vec<String> = ["UI thread", "Render", "GPU", "Replay median", "Cost"]
        .map(str::to_owned)
        .to_vec();
    for id in SceneId::ALL {
        expected_rows.extend((0..id.frames().len()).map(|frame| frame_label(id, frame)));
    }
    expected_rows.sort();
    assert_eq!(
        expected_rows.len(),
        62,
        "57 frames of the thirteen shapes and the calibration scenes, and five report rows"
    );
    assert_eq!(rows, expected_rows, "every frame, and nothing else");
}

#[test]
fn choosing_a_scene_shows_it_and_rests() {
    let mut p = lab();
    for id in SceneId::ALL {
        for (frame, f) in id.frames().iter().enumerate() {
            let label = frame_label(id, frame);
            click(&mut p, &label);
            assert!(!shows_chooser(&mut p), "{label}: the lab page is covered");
            let shown = p.settle();
            let empty = id == SceneId::Calibration(Calibration::Empty);
            if id == SceneId::List {
                let rows = holding(&tree(&mut p.app), "Row ").len();
                assert!(rows > 0, "{label}: the list rows show");
            } else {
                // The scene fills the surface: the page draws nothing around it.
                let counts = shown.instance_counts();
                assert_eq!(counts == [0; 7], empty, "{label}: {counts:?}");
            }
            // The caret and the spinner keep a timer; a held back is the host's, not shown.
            let timer = matches!(f.timer, Some(Timer::Caret | Timer::Spinner));
            assert_at_rest(&mut p, &label, timer);
            leave(&mut p, id, frame);
            assert_at_rest(&mut p, "the list again", false);
        }
    }
}

#[test]
fn system_back_returns_from_every_frame() {
    let mut p = lab();
    for id in SceneId::ALL {
        for frame in 0..id.frames().len() {
            click(&mut p, &frame_label(id, frame));
            leave(&mut p, id, frame);
        }
    }
    // Nothing the scenes left behind shadows the navigator: Back goes on to Home, and on the
    // root it is the platform's.
    assert!(p.app.can_go_back());
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    refresh(&mut p);
    assert_eq!(p.depth(), 1);
    assert!(!p.app.can_go_back(), "the root screen: the platform's turn");
    assert!(!p.app.back(BackEvent::Invoked));
}

/// A frame whose picture the page can make exactly: it ends at rest with no timer, and none
/// of its steps up to it is the host's.
fn is_exact(id: SceneId, frame: usize) -> bool {
    let frames = &id.frames()[..=frame];
    let f = &frames[frame];
    f.at_rest
        && f.timer.is_none()
        && frames
            .iter()
            .flat_map(|f| f.steps)
            .all(|s| !matches!(s, Step::FontScale(_)))
        && f.steps.iter().all(|s| !s.is_host())
}

#[test]
fn a_shown_frame_is_the_scene_sets_picture() {
    let config = Config {
        name: "test phone",
        width_px: W,
        height_px: H,
        scale: SCALE,
    };
    let mut compared = 0;
    for dark in [false, true] {
        let mut p = lab();
        p.app.set_system_dark(dark);
        p.settle();
        for id in SceneId::ALL {
            if id == SceneId::List {
                continue;
            }
            let mut reference = Shown::new(id, config, dark);
            for (frame, f) in id.frames().iter().enumerate() {
                let expected = reference.draw(f);
                if !is_exact(id, frame) {
                    continue;
                }
                click(&mut p, &frame_label(id, frame));
                let (shown, clear) = settle_app_with_clear(&mut p.app, &mut p.now);
                let label = format!("{} dark={dark}", frame_label(id, frame));
                assert_eq!(geometry(&shown), geometry(&expected), "{label}");
                assert_eq!(clear, reference.clear, "{label}: the clear colour");
                compared += 1;
                leave(&mut p, id, frame);
            }
        }
    }
    assert_eq!(compared, 2 * 32, "the exact frames, in both themes");
}

#[test]
fn the_settled_island_frame_runs_settled() {
    // The lab times a shown frame over its 20-frame run. S9's settled frame must be the settled
    // dialog from the first frames of that run; the island's enter lasts longer than the run.
    let config = Config {
        name: "test phone",
        width_px: W,
        height_px: H,
        scale: SCALE,
    };
    let id = SceneId::IslandDialog;
    let mut reference = Shown::new(id, config, false);
    let settled = id.frames().iter().map(|f| reference.draw(f)).last();
    let mut p = lab();
    press(&mut p, &frame_label(id, 1));
    let mut last = None;
    for _ in 0..RUN_FRAMES {
        last = p.frame().or(last);
    }
    let last = last.expect("the run draws");
    assert_eq!(
        geometry(&last),
        geometry(&settled.expect("a settled frame")),
        "the run's last frame is the settled dialog"
    );
}

#[test]
fn the_list_scene_is_not_a_second_gallery() {
    let mut p = lab();
    click(&mut p, &frame_label(SceneId::List, 1));
    let u = tree(&mut p.app);
    one(&u, Role::Button, "Back");
    assert_eq!(holding(&u, "Gallery").len(), 0, "no home page inside");
    assert!(!holding(&u, "Row ").is_empty(), "the list rows show");
    // Its shell is the gallery's own, which the meter measures with.
    assert!(p.app.can_go_back());
}

#[test]
fn twenty_frame_run_draws_twenty_then_rests() {
    let mut p = lab();
    assert_eq!(run_counter(&mut p), "Frames run: 0 of 20");
    let drawn = run_frames(&mut p, |p, n| {
        let expected = n.min(RUN_FRAMES);
        if n == 5 || n == RUN_FRAMES - 1 || n == RUN_FRAMES || n == RUN_FRAMES + 3 {
            assert_eq!(run_counter(p), format!("Frames run: {expected} of 20"));
        }
    });
    // No report came: the run waits for one, then rests.
    let waited = i64::from(REPORT_WAIT_MS) * 1_000_000 / FRAME_NS;
    assert!(
        i64::from(drawn - RUN_FRAMES) >= waited - 2,
        "{drawn} frames: waited for a report"
    );
    assert_eq!(run_counter(&mut p), "Frames run: 20 of 20");
    assert_at_rest(&mut p, "after the run", false);
}

#[test]
fn a_tap_mid_run_changes_nothing() {
    let mut p = lab();
    let first = run_frames(&mut p, |p, n| {
        if n == 5 {
            let u = tree(&mut p.app);
            let run = one(&u, Role::Button, "Run 20 frames");
            assert!(act(&mut p.app, run, Action::Click));
        }
    });
    assert_eq!(run_counter(&mut p), "Frames run: 20 of 20");
    // A run with no second tap lasts as long.
    assert_eq!(
        run_frames(&mut p, |_, _| {}),
        first,
        "the tap added nothing"
    );
    assert_eq!(run_counter(&mut p), "Frames run: 20 of 20");
}

#[test]
fn the_run_waits_for_a_later_report() {
    // A report that arrives before the last frame does not end the run.
    let mut p = lab();
    let early = run_frames(&mut p, |p, n| {
        if n == 10 {
            p.app.set_frame_report(full_report());
        }
    });
    assert!(
        early > RUN_FRAMES + 30,
        "an early report ends nothing: {early}"
    );
    // One written after it does, at the next frame.
    let mut fresh = full_report();
    fresh.ui_ns = 410_000;
    let drawn = run_frames(&mut p, |p, n| {
        if n == RUN_FRAMES + 5 {
            p.app.set_frame_report(fresh);
        }
    });
    assert_eq!(
        drawn,
        RUN_FRAMES + 6,
        "the run rests after the fresh report"
    );
    assert_at_rest(&mut p, "after the report", false);
}

#[test]
fn a_report_written_in_flight_is_ignored() {
    // With no report the run lasts to the timeout.
    let mut p = lab();
    let timeout = run_frames(&mut p, |_, _| {});
    // One written after frame 21, before the lag has passed, is not a report of the run's end.
    // The frame numbers are fixed: they pin the lag at 2.
    let mut early = full_report();
    early.ui_ns = 1_000;
    let ignored = run_frames(&mut p, |p, n| {
        if n == RUN_FRAMES + 1 {
            p.app.set_frame_report(early);
        }
    });
    assert_eq!(ignored, timeout, "a report in flight ends nothing");
    // One written after frame 22 ends it.
    let mut later = early;
    later.ui_ns = 2_000;
    let ended = run_frames(&mut p, |p, n| {
        if n == RUN_FRAMES + 2 {
            p.app.set_frame_report(later);
        }
    });
    assert!(ended < timeout, "{ended} frames against {timeout}");
}

#[test]
fn a_timed_out_run_keeps_no_old_numbers() {
    let mut p = lab();
    // A report from before the run, as another scene's would be.
    p.app.set_frame_report(full_report());
    press(&mut p, &frame_label(SceneId::CardFeed, 0));
    assert!(
        p.app.shows_frame_stats(),
        "a scene on the surface still has the host send reports"
    );
    p.settle();
    leave(&mut p, SceneId::CardFeed, 0);
    let u = tree(&mut p.app);
    assert_eq!(
        line(&u, "Last run"),
        "Last run, S2 Card feed: top: ui -- ms · render -- ms · gpu -- ms · replay -- ms"
    );
}

#[test]
fn leaving_mid_run_keeps_no_numbers_and_rests() {
    let mut p = lab();
    press(&mut p, &frame_label(SceneId::CardFeed, 0));
    for _ in 0..5 {
        assert!(p.frame().is_some(), "the run is going");
    }
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    refresh(&mut p);
    assert!(shows_chooser(&mut p));
    assert!(!holding(&tree(&mut p.app), "No run yet").is_empty());
    assert_at_rest(&mut p, "after leaving mid-run", false);
}

#[test]
fn the_list_keeps_its_place_across_a_scene() {
    let mut p = lab();
    let last = SceneId::ALL[SceneId::ALL.len() - 1];
    let label = frame_label(last, 0);
    let has = |u: &TreeUpdate, l: &str| u.nodes.iter().any(|(_, n)| n.label() == Some(l));
    // Scrolled to the end, the first card is out of the tree and the last one is in.
    let end = list_pages(&mut p).pop().expect("a page");
    assert!(!has(&end, "S1 List: top") && has(&end, &label));
    click(&mut p, &label);
    leave(&mut p, last, 0);
    let after = tree(&mut p.app);
    assert!(
        has(&after, &label),
        "the same card shows, with no scrolling"
    );
    assert!(!has(&after, "S1 List: top"), "the list was not reset");
}

#[test]
fn a_scene_runs_numbers_reach_the_list() {
    let mut p = lab();
    assert!(!holding(&tree(&mut p.app), "No run yet").is_empty());
    press(&mut p, &frame_label(SceneId::CardFeed, 0));
    let mut report = full_report();
    let mut drawn = 0;
    while p.frame().is_some() {
        drawn += 1;
        assert!(drawn < 200, "the run stops");
        if drawn == RUN_FRAMES + 4 {
            report.ui_ns = 510_000;
            p.app.set_frame_report(report);
        }
    }
    // The call that sees the report ends the run and draws nothing itself.
    assert!(
        (RUN_FRAMES + 4..=RUN_FRAMES + 5).contains(&drawn),
        "the scene's run ends on the report: {drawn}"
    );
    leave(&mut p, SceneId::CardFeed, 0);
    let u = tree(&mut p.app);
    assert_eq!(
        line(&u, "Last run"),
        "Last run, S2 Card feed: top: ui 0.51 ms · render 0.12 ms · gpu 0.09 ms · replay 0.20 ms"
    );
}

/// A report with every number set: 0.31, 0.12, 0.09 and 0.20 ms, and a scene of 12 instances.
fn full_report() -> FrameReport {
    let mut r = FrameReport::new();
    r.ui_ns = 310_000;
    r.render_ns = 120_000;
    r.gpu_ns = Some(90_000);
    r.replay_median_ns = Some(200_000);
    r.cost.instances = 12;
    r.cost.batches = 3;
    r.cost.draws = 3;
    r.cost.surface_px = 1_000.0;
    r.cost.blended_plain = ClassCost::new(12, 2_500.0);
    r
}

#[test]
fn frames_missing_a_host_step_say_so() {
    let mut p = lab();
    // A frame's note is its row's subtitle, which a service reads as the row's value.
    let mut notes = Vec::new();
    for page in list_pages(&mut p) {
        for (_, n) in page
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::ListItem)
        {
            if let Some(label) = n.label() {
                notes.push((label.to_owned(), n.value().unwrap_or_default().to_owned()));
            }
        }
    }
    let mut expected = vec![
        (
            "S4 Text page: top at font scale 1.3",
            "Set the font scale to 1.3",
        ),
        (
            "S4 Text page: scrolled at font scale 1.3",
            "Set the font scale to 1.3",
        ),
        ("S5 Form: caret off", "The caret blinks by itself"),
        ("S7 Transition: slide frame 3", "The slide runs at once"),
        ("S7 Transition: slide frame 6", "The slide runs at once"),
        ("S7 Transition: slide frame 9", "The slide runs at once"),
        (
            "S7 Transition: back held half way",
            "A held back is the system's",
        ),
        (
            "S9 Island dialog half way: part way",
            "The dialog's motion runs at once",
        ),
        (
            "S10 Glass bars: spinner only",
            "The spinner steps by itself",
        ),
    ];
    let steps: Vec<String> = (1..=10)
        .map(|n| format!("S6 Small change: step {n}"))
        .collect();
    expected.extend(
        steps
            .iter()
            .map(|s| (s.as_str(), "The spinner steps by itself")),
    );
    for id in SceneId::ALL {
        for frame in 0..id.frames().len() {
            let label = frame_label(id, frame);
            let mut found: Vec<_> = notes.iter().filter(|(l, _)| *l == label).collect();
            found.dedup();
            assert_eq!(found.len(), 1, "{label} is one row: {found:?}");
            let note = &found[0].1;
            match expected.iter().find(|(l, _)| *l == label) {
                Some((_, what)) => assert!(note.contains(what), "{label}: {note:?}"),
                None => assert!(note.is_empty(), "{label} is exact: {note:?}"),
            }
        }
    }
}

#[test]
fn the_lab_page_meets_the_component_contract() {
    let mut p = lab();
    // On every page of the list: each button is named once, and is 44 dp (the look's minimum target) or more on both sides.
    for page in list_pages(&mut p) {
        let (_, list) = page
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::ScrollView)
            .expect("list");
        let view = list.bounds().expect("the list has bounds");
        let mut names = Vec::new();
        for (_, n) in page.nodes.iter().filter(|(_, n)| n.role() == Role::Button) {
            let name = n.label().expect("every button is named").to_owned();
            let b = n.bounds().expect("a button has bounds");
            // A button cut by the list's edge reports the part that shows. Back is the top bar's
            // icon button: the look's own minimum target, 44 dp, in both sizes.
            let cut = b.y0 <= view.y0 + 0.01 || b.y1 >= view.y1 - 0.01;
            // The Look control's segments are 34 dp boxes that reach the 44 dp target by a hit
            // outset (the widget's own test pins it), which a node's bounds do not show.
            let segment = ["Glass", "Soft"].contains(&name.as_str());
            assert!(cut || segment || b.height() >= 43.99, "{name}: {b:?} dp");
            assert!(b.width() >= 43.99, "{name}: {b:?} dp");
            names.push(name);
        }
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count, "no two buttons share a name");
    }
    // The counter and the notes are in the scroll view's top: the loop above left it at its end.
    scroll_to_top(&mut p);
    let u = tree(&mut p.app);
    // The counter and the notes are plain labels: nothing announces them.
    for needle in ["Frames run", "No run yet", "No sequence yet"] {
        let id = holding(&u, needle)[0];
        let (_, n) = u.nodes.iter().find(|(i, _)| *i == id).expect("node");
        assert_eq!(n.role(), Role::Label, "{needle}");
        assert!(
            n.live().is_none_or(|l| l == accesskit::Live::Off),
            "{needle}"
        );
    }
    // The keyboard: Tab reaches Back, the Look control (one stop), both run buttons, then the
    // first frame row, and Enter shows it. The Frame rows have no handler and are not stops.
    let tab = KeyEvent::new(Key::Tab, Modifiers::default());
    for _ in 0..5 {
        assert!(p.app.key_event(tab));
    }
    assert!(
        p.app
            .key_event(KeyEvent::new(Key::Enter, Modifiers::default()))
    );
    p.settle();
    assert!(!shows_chooser(&mut p), "Enter on a frame shows its scene");
}

#[test]
fn lab_page_follows_dark_scale_and_bold() {
    let mut p = lab();
    let light = p.settle();
    let elements = AppCounts::of(&p.app).live_elements;
    let area = |s: &Scene| -> f32 {
        testing::instances(s)
            .glyphs
            .iter()
            .map(|g| g.bounds[2] * g.bounds[3])
            .sum()
    };
    assert!(
        !quads(&light, default_theme(false).colors.surface).is_empty(),
        "cards"
    );
    p.app.set_system_dark(true);
    let dark = p.settle();
    assert!(
        !quads(&dark, default_theme(true).colors.surface).is_empty(),
        "dark cards"
    );
    assert!(
        quads(&dark, default_theme(false).colors.surface).is_empty(),
        "no light card left"
    );
    p.app.set_system_dark(false);
    p.settle();
    // The home screen under this page has two canvases (the Theme control's thumb and the
    // Reduce motion switch's knob), each of which makes one reactive node at its first repaint
    // after a change of dark mode; no later change makes another.
    let nodes = AppCounts::of(&p.app).live_reactive_nodes;
    p.app.set_font_scale(2.0);
    let large = p.settle();
    assert!(
        area(&large) > area(&light) * 1.5,
        "text follows the font scale"
    );
    p.app.set_font_scale(1.0);
    let normal = p.settle();
    p.app.set_font_weight_adjustment(300);
    let bold = p.settle();
    let uvs = |s: &Scene| -> Vec<[f32; 4]> {
        testing::instances(s).glyphs.iter().map(|g| g.uv).collect()
    };
    assert_ne!(uvs(&bold), uvs(&normal), "bold text draws other glyphs");
    assert_eq!(
        AppCounts::of(&p.app).live_elements,
        elements,
        "nothing rebuilt"
    );
    assert_eq!(
        AppCounts::of(&p.app).live_reactive_nodes,
        nodes,
        "no reactive node made"
    );
}

/// Draws 10 repaints of the same scene: it is the same, in the same room.
fn assert_steady(p: &mut Phone, what: &str) {
    let draw = |p: &mut Phone| {
        p.app.repaint_all();
        p.now += FRAME_NS;
        let drawn = p.app.frame(p.now).expect("repainted");
        let seen = (
            drawn.scene.instance_counts(),
            drawn.scene.instance_capacities(),
        );
        p.app.recycle_scene(drawn.scene);
        seen
    };
    draw(p);
    let first = draw(p);
    let counts = AppCounts::of(&p.app);
    for _ in 0..10 {
        assert_eq!(draw(p), first, "{what}: the same scene in the same room");
    }
    let after = AppCounts::of(&p.app);
    assert_eq!(
        after.live_reactive_nodes, counts.live_reactive_nodes,
        "{what}: no node made"
    );
    assert_eq!(
        after.measure_calls, counts.measure_calls,
        "{what}: nothing measured again"
    );
    assert_eq!(
        after.layout_passes, counts.layout_passes,
        "{what}: nothing laid out again"
    );
}

#[test]
fn the_resting_lab_page_keeps_its_scene_steady() {
    let mut p = lab();
    assert_at_rest(&mut p, "the list", false);
    assert_steady(&mut p, "the list");
    click(&mut p, &frame_label(SceneId::CardFeed, 0));
    assert_at_rest(&mut p, "a shown scene", false);
    assert_steady(&mut p, "a shown scene");
    leave(&mut p, SceneId::CardFeed, 0);
    p.app.set_frame_report(full_report());
    p.settle();
    assert_at_rest(&mut p, "a report alone", false);
}

#[test]
fn leaving_the_lab_page_frees_the_scene() {
    let mut p = phone();
    p.settle();
    let home = AppCounts::of(&p.app).live_elements;
    let home_nodes = AppCounts::of(&p.app).live_reactive_nodes;
    p.open(LAB_PAGE);
    for (id, frame) in [(SceneId::List, 0), (SceneId::CardFeed, 0)] {
        click(&mut p, &frame_label(id, frame));
        // The scene that fills the surface replaces the shell and the home screen with it.
        assert!(
            AppCounts::of(&p.app).live_elements > 50,
            "the scene is built"
        );
        leave(&mut p, id, frame);
    }
    // The Lab tab is shown at its root: system Back shows the Home tab.
    assert!(p.app.back(BackEvent::Invoked));
    p.settle();
    refresh(&mut p);
    assert_eq!(p.depth(), 1);
    assert_eq!(
        AppCounts::of(&p.app).live_elements,
        home,
        "the page and its scenes are gone"
    );
    assert_eq!(
        AppCounts::of(&p.app).live_reactive_nodes,
        home_nodes,
        "no reactive node of the scenes or the old shells is left"
    );
}
