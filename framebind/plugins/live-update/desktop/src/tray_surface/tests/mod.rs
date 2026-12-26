//! The surface over a fake shell: what is on screen after each show and each end, also when the
//! shell refuses, does not answer, or lost the icon, and when an end overtakes a show.

use std::borrow::Cow;
use std::sync::mpsc;
use std::sync::{Arc, mpsc::Receiver, mpsc::Sender};
use std::thread;

use framebind_plugin_live_update::platform::PostedLockScreen;
use framebind_plugin_live_update::{Progress, Segment};

use super::*;
use fake::{APP, FakeTray, Gate, LONG};

mod engine;
mod fake;

const PUBLIC: PostedLockScreen<'static> = PostedLockScreen::ShownUnlessUserHidesContent {
    public_title: Some("Public"),
};
const HIDDEN: PostedLockScreen<'static> = PostedLockScreen::Hidden;
const SHOWN: PostedLockScreen<'static> = PostedLockScreen::Shown;

fn surface() -> (FakeTray, TraySurface<FakeTray>) {
    let tray = FakeTray::new();
    (tray.clone(), TraySurface::new(tray))
}

fn content(title: &'static str, mode: PostedLockScreen<'static>) -> PostedContent<'static> {
    let mut content = PostedContent::new(title);
    content.text = Some("Text");
    content.chip_text = Some("Chip");
    content.lock_screen = mode;
    content
}

fn with_progress(title: &'static str, value: u32) -> PostedContent<'static> {
    let mut content = content(title, HIDDEN);
    content.progress = Cow::Owned(Progress::Determinate { value, max: 100 });
    content
}

fn at(value: u64) -> Bar {
    Bar::At { value, max: 100 }
}

type Surface = TraySurface<FakeTray>;

fn assert_shown(surface: &Surface, slot: usize, is_first: bool, content: &PostedContent<'_>) {
    assert_eq!(surface.post(slot, is_first, content), Ok(Outcome::Shown));
}

/// Nothing is on screen, and what Windows may keep of the last icon is the app's name alone.
fn assert_nothing_on_screen(tray: &FakeTray) {
    let desktop = tray.desktop();
    assert_eq!(desktop.icon, None);
    assert_eq!(desktop.bar, Bar::None);
    let neutral = ("App".to_owned(), Vec::new());
    let last = desktop.last_told.as_ref();
    assert!(last.is_none_or(|last| *last == neutral), "{last:?} is kept");
}

#[test]
fn a_hidden_live_update_shows_its_title_in_the_tooltip_alone() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    assert_eq!(tray.tip().as_deref(), Some("Upload"));
    assert_eq!(tray.balloons(), Vec::<String>::new());
}

#[test]
fn a_first_show_raises_one_balloon_and_a_later_one_none() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", SHOWN));
    assert_shown(&surface, 0, false, &content("Upload 2", SHOWN));
    assert_eq!(tray.tip().as_deref(), Some("Upload 2"));
    assert_eq!(tray.balloons(), ["App"]);
    assert_eq!(tray.take_calls(), ["add", "change", "change"]);
}

#[test]
fn a_public_balloon_holds_no_title_of_the_content() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", PUBLIC));
    assert_eq!(tray.balloons(), ["Public"]);
    let no_title = PostedLockScreen::ShownUnlessUserHidesContent { public_title: None };
    assert_shown(&surface, 1, true, &content("Sync", no_title));
    assert_eq!(tray.balloons()[1], "App");
    assert_eq!(tray.tip().as_deref(), Some("Sync"));
}

#[test]
fn a_system_that_keeps_balloons_gets_none() {
    let (tray, surface) = surface();
    tray.desktop().raises_balloons = false;
    assert_shown(&surface, 0, true, &content("Upload", SHOWN));
    assert_eq!(tray.tip().as_deref(), Some("Upload"));
    assert_eq!(tray.balloons(), Vec::<String>::new());
}

/// Windows writes the tooltip an icon is added with to the registry, where it stays.
#[test]
fn an_icon_is_added_with_the_apps_name() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", SHOWN));
    assert_shown(&surface, 1, true, &content("Sync", SHOWN));
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_eq!(tray.desktop().first_tips, ["App", "App"]);
    assert_eq!(tray.tip().as_deref(), Some("Sync"));
    tray.desktop().app_name = None;
    assert_eq!(surface.end(1), Ok(Removal::Done));
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    assert_eq!(tray.desktop().first_tips[2], "");
}

#[test]
fn a_title_is_wiped() {
    let (_, freed) = framebind_test::free_spy::watch("marked title", || {
        let mut state = State::default();
        state.keep(0, true, &content("a marked title", HIDDEN));
        let tip = state.tip().expect("a title");
        state.keep(0, false, &content("Upload", HIDDEN));
        drop(tip);
        state.keep(0, false, &content("a marked title", HIDDEN));
    });
    assert_eq!(freed, 0, "no block is freed with the title in it");
}

/// What an earlier balloon shows can still be on screen.
#[test]
fn a_mode_that_allows_less_takes_the_balloon_away() {
    for before in [SHOWN, PUBLIC] {
        let after = HIDDEN;
        let (tray, surface) = surface();
        assert_shown(&surface, 0, true, &content("Upload", before));
        assert_eq!(tray.balloons().len(), 1);
        assert_shown(&surface, 0, false, &content("Upload", after));
        assert_eq!(tray.balloons(), Vec::<String>::new());
        assert_eq!(tray.tip().as_deref(), Some("Upload"));
        assert_eq!(
            tray.take_calls(),
            ["add", "change", "change", "delete", "add", "change"]
        );
        // Once is enough.
        assert_shown(&surface, 0, false, &content("Upload", after));
        assert_eq!(tray.take_calls(), ["change"]);
    }
}

#[test]
fn the_last_end_leaves_nothing() {
    let (tray, surface) = surface();
    assert_shown(&surface, 2, true, &with_progress("Upload", 40));
    assert_eq!(tray.desktop().bar, at(40));
    assert_eq!(surface.end(2), Ok(Removal::Done));
    assert_nothing_on_screen(&tray);
    tray.take_calls();
    // A second end asks for nothing.
    assert_eq!(surface.end(2), Ok(Removal::Done));
    assert_eq!(surface.end_all(), Ok(Removal::Done));
    assert_eq!(tray.take_calls(), Vec::<&str>::new());
}

#[test]
fn an_end_before_any_show_calls_nothing() {
    let (tray, surface) = surface();
    assert_eq!(surface.end_all(), Ok(Removal::Done));
    assert_eq!(tray.take_calls(), Vec::<&str>::new());
}

#[test]
fn end_all_leaves_nothing_of_several() {
    let (tray, surface) = surface();
    for slot in 0..MAX_LIVE_UPDATES {
        assert_shown(&surface, slot, true, &content("Upload", SHOWN));
    }
    assert_eq!(tray.balloons().len(), MAX_LIVE_UPDATES);
    assert_eq!(surface.end_all(), Ok(Removal::Done));
    assert_nothing_on_screen(&tray);
}

#[test]
fn one_end_of_two_leaves_the_others_title_and_no_balloon() {
    for (ended, left) in [(0, "Sync"), (1, "Upload")] {
        let (tray, surface) = surface();
        assert_shown(&surface, 0, true, &content("Upload", SHOWN));
        assert_shown(&surface, 1, true, &content("Sync", SHOWN));
        assert_eq!(tray.tip().as_deref(), Some("Sync"), "the last started");
        tray.take_calls();
        assert_eq!(surface.end(ended), Ok(Removal::Done));
        assert_eq!(tray.tip().as_deref(), Some(left));
        assert_eq!(
            tray.balloons(),
            Vec::<String>::new(),
            "no balloon comes again"
        );
        assert_eq!(tray.take_calls(), ["change", "delete", "add", "change"]);
    }
}

/// With no balloon to take away the icon stays, and a new tooltip is all that changes.
#[test]
fn one_end_of_two_without_a_balloon_changes_the_tooltip() {
    for (ended, left) in [(0, "Sync"), (1, "Upload")] {
        let (tray, surface) = surface();
        assert_shown(&surface, 0, true, &with_progress("Upload", 40));
        assert_shown(&surface, 1, true, &with_progress("Sync", 10));
        tray.take_calls();
        assert_eq!(surface.end(ended), Ok(Removal::Done));
        assert_eq!(tray.tip().as_deref(), Some(left));
        assert_eq!(tray.take_calls(), ["change", "bar"]);
        assert_eq!(surface.end(ended), Ok(Removal::Done));
        assert_eq!(tray.take_calls(), Vec::<&str>::new(), "it is over");
        // The later shows of the other leave the icon where it is.
        assert_shown(&surface, 1 - ended, false, &content(left, HIDDEN));
        assert_eq!(tray.take_calls()[0], "change");
        assert_eq!(surface.end_all(), Ok(Removal::Done));
        assert_nothing_on_screen(&tray);
    }
}

#[test]
fn a_refused_new_tooltip_has_the_icon_deleted() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    assert_shown(&surface, 1, true, &content("Sync", HIDDEN));
    tray.take_calls();
    tray.desktop().refused = 1;
    assert_eq!(surface.end(1), Ok(Removal::Done));
    assert_eq!(tray.tip().as_deref(), Some("Upload"));
    assert_eq!(
        tray.take_calls(),
        ["change", "change", "delete", "add", "change"]
    );
    // Without an answer there is one wait, and the end is made again.
    tray.desktop().unanswered = 1;
    assert_shown_after_failed_end(&tray, &surface);
}

fn assert_shown_after_failed_end(tray: &FakeTray, surface: &Surface) {
    tray.desktop().unanswered = 0;
    assert_shown(surface, 1, true, &content("Sync", HIDDEN));
    tray.take_calls();
    tray.desktop().unanswered = 1;
    assert!(surface.end(1).is_err());
    assert_eq!(tray.take_calls(), ["change"]);
    assert_eq!(surface.end(1), Ok(Removal::Done));
    assert_eq!(tray.tip().as_deref(), Some("Upload"));
}

/// The tooltip does not change hands with each update of two.
#[test]
fn a_later_show_of_an_older_live_update_keeps_the_newests_title() {
    let (tray, surface) = surface();
    assert_shown(&surface, 1, true, &with_progress("Upload", 40));
    assert_shown(&surface, 0, true, &with_progress("Sync", 10));
    assert_shown(&surface, 1, false, &with_progress("Upload", 60));
    assert_eq!(tray.tip().as_deref(), Some("Sync"));
    assert_eq!(tray.desktop().bar, at(10));
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_eq!(tray.tip().as_deref(), Some("Upload"));
    assert_eq!(tray.desktop().bar, at(60));
}

#[test]
fn the_bar_is_the_newest_that_has_one() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &with_progress("Upload", 40));
    assert_shown(&surface, 1, true, &content("Sync", HIDDEN));
    assert_eq!(tray.desktop().bar, at(40));
    assert_shown(&surface, 0, false, &content("Upload", HIDDEN));
    assert_eq!(tray.desktop().bar, Bar::None, "a show without one ends it");
    let mut journey = content("Trip", HIDDEN);
    journey.progress = Cow::Owned(Progress::Journey {
        value: 3,
        segments: vec![Segment {
            length: 100,
            color: framebind_core::Rgba(0, 0, 0, 255),
        }],
        points: Vec::new(),
    });
    assert_shown(&surface, 2, true, &journey);
    assert_eq!(tray.desktop().bar, at(3));
}

/// A button that is gone, or not made yet, is no failure of the show; the next show tries again.
#[test]
fn a_show_without_a_button_is_shown() {
    let (tray, surface) = surface();
    tray.desktop().has_button = false;
    assert_shown(&surface, 0, true, &with_progress("Upload", 40));
    tray.desktop().has_button = true;
    assert_shown(&surface, 0, false, &with_progress("Upload", 50));
    assert_eq!(tray.desktop().bar, at(50));
}

/// The icon and its text are gone for certain, the bar is not known to be.
#[test]
fn a_bar_that_does_not_go_is_asked_for_again() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &with_progress("Upload", 40));
    tray.desktop().has_button = false;
    assert_eq!(surface.end(0), Ok(Removal::Asked));
    assert_eq!(tray.tip(), None);
    tray.desktop().has_button = true;
    tray.take_calls();
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_nothing_on_screen(&tray);
    assert_eq!(tray.take_calls(), ["bar"]);
}

/// The second removal of a slot must not take a newer live update's balloon.
#[test]
fn a_second_end_leaves_a_newer_live_update_alone() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &with_progress("Upload", 40));
    tray.desktop().has_button = false;
    assert_eq!(surface.end(0), Ok(Removal::Asked));
    assert_shown(&surface, 1, true, &content("Sync", SHOWN));
    tray.desktop().has_button = true;
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_eq!(tray.balloons(), ["App"]);
    assert_eq!(tray.desktop().bar, Bar::None);
}

#[test]
fn with_no_window_nothing_is_shown() {
    let (tray, surface) = surface();
    tray.desktop().is_visible = false;
    let show = surface.post(0, true, &with_progress("Upload", 40));
    assert_eq!(show, Ok(Outcome::NotificationsOff));
    assert_eq!(tray.take_calls(), Vec::<&str>::new());
    assert_eq!(surface.end_all(), Ok(Removal::Done));
    tray.desktop().is_visible = true;
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
}

/// The icon belongs to the window, not to its being visible.
#[test]
fn a_window_that_hides_keeps_its_icon() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", SHOWN));
    tray.desktop().is_visible = false;
    assert_shown(&surface, 0, false, &content("Upload 2", HIDDEN));
    assert_eq!(tray.tip().as_deref(), Some("Upload 2"));
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_nothing_on_screen(&tray);
}

#[test]
fn a_new_window_takes_the_icon_over() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", SHOWN));
    let new = Window(0x200);
    tray.desktop().windows = vec![new];
    assert_shown(&surface, 0, false, &with_progress("Upload", 40));
    assert_eq!(
        tray.take_calls(),
        ["add", "change", "change", "delete", "add", "change", "bar"]
    );
    let icon = tray.desktop().icon.clone().expect("an icon");
    assert_eq!(icon.window, new);
}

#[test]
fn an_end_after_its_window_is_gone_deletes_the_icon() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &with_progress("Upload", 40));
    assert_shown(&surface, 1, true, &content("Sync", HIDDEN));
    tray.desktop().windows.clear();
    // Its button went with it.
    tray.desktop().has_button = false;
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_eq!(
        tray.tip(),
        None,
        "no icon is added for a window that is gone"
    );
}

/// No icon can be added for such a window, so a second refusal has to do.
#[test]
fn an_icon_of_a_gone_window_that_the_shell_lost_is_gone() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    tray.take_calls();
    tray.desktop().windows.clear();
    tray.desktop().icon = None;
    tray.desktop().unanswered_after = Some(2);
    assert!(surface.end(0).is_err(), "the look has no answer");
    assert_eq!(surface.end(0), Ok(Removal::Done));
    let calls = ["change", "delete", "find"];
    assert_eq!(tray.take_calls(), [calls, calls].concat());
}

/// The deletion is refused while the icon is there.
#[test]
fn an_icon_of_a_gone_window_that_is_still_there_is_not_gone() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    tray.desktop().windows.clear();
    tray.desktop().refused = 2;
    assert!(surface.end(0).is_err());
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_nothing_on_screen(&tray);
}

/// Explorer started again, and knows no icon.
#[test]
fn an_icon_the_shell_lost_is_added_again() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    tray.desktop().icon = None;
    assert_shown(&surface, 0, false, &content("Upload 2", HIDDEN));
    assert_eq!(tray.tip().as_deref(), Some("Upload 2"));
    assert_eq!(tray.desktop().pauses, 0);
}

/// An icon that could be added was not there, and its deletion leaves the app's name behind.
#[test]
fn an_end_of_an_icon_the_shell_lost_proves_that_it_is_gone() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    tray.take_calls();
    tray.desktop().icon = None;
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_eq!(tray.take_calls(), ["change", "delete", "add", "delete"]);
    assert_nothing_on_screen(&tray);
}

/// A shell can refuse for a moment what it could do, as when the computer wakes up, which is when
/// an app locks. No number of refusals says that the icon is gone.
#[test]
fn a_shell_that_refuses_everything_is_never_believed() {
    for refused in 1..=12 {
        let (tray, surface) = surface();
        assert_shown(&surface, 0, true, &with_progress("Upload", 40));
        tray.desktop().refused = refused;
        // The engine makes a failed removal again by itself.
        for _ in 0..5 {
            if surface.end_all().is_ok() {
                break;
            }
        }
        assert_eq!(tray.desktop().refused, 0, "{refused}: done too early");
        assert_nothing_on_screen(&tray);
    }
}

/// The deletion worked and the tooltip before it did not, so Windows may keep the title.
#[test]
fn a_deletion_behind_a_refused_tooltip_is_not_enough() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", SHOWN));
    tray.take_calls();
    tray.desktop().refused = 1;
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_eq!(tray.take_calls(), ["change", "delete", "add", "delete"]);
    assert_nothing_on_screen(&tray);
}

/// The icon goes at once, and the end is made again for what Windows may keep.
#[test]
fn a_tooltip_without_an_answer_is_followed_by_the_deletion() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &with_progress("Upload", 40));
    tray.take_calls();
    tray.desktop().unanswered = 1;
    assert!(surface.end(0).is_err());
    assert_eq!(tray.tip(), None);
    assert_eq!(surface.end(0), Ok(Removal::Done));
    let calls = tray.take_calls();
    assert_eq!(
        calls,
        [
            "change", "delete", "change", "delete", "add", "delete", "bar"
        ],
        "the bar waits for a shell that answers"
    );
    assert_nothing_on_screen(&tray);
}

/// Each call of an end in turn has no answer, with and without its effect.
#[test]
fn an_end_without_an_answer_fails_and_is_made_again() {
    for lands in [false, true] {
        for before in 0..4 {
            let (tray, surface) = surface();
            assert_shown(&surface, 0, true, &with_progress("Upload", 40));
            let icon = tray.desktop().icon.clone();
            if before > 1 {
                // So that the end comes to its add and its second deletion.
                tray.desktop().icon = None;
            }
            tray.desktop().unanswered_after = Some(before);
            tray.desktop().lands_unanswered = lands;
            assert!(surface.end(0).is_err(), "{before} {lands} {icon:?}");
            assert_eq!(surface.end(0), Ok(Removal::Done), "{before} {lands}");
            assert_nothing_on_screen(&tray);
        }
    }
}

/// `end_all` reaches an icon that no live update has any more.
#[test]
fn a_failed_end_is_not_forgotten() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    tray.desktop().refused = 3;
    assert!(surface.end(0).is_err());
    assert_eq!(tray.tip().as_deref(), Some("Upload"));
    assert_eq!(surface.end_all(), Ok(Removal::Done));
    assert_nothing_on_screen(&tray);
}

/// A shell that never took an icon has none to remove.
#[test]
fn a_refused_icon_is_not_asked_for_at_the_end() {
    let (tray, surface) = surface();
    tray.desktop().refused = 100;
    let show = surface.post(0, true, &content("Upload", SHOWN));
    assert_eq!(
        show,
        Err(PluginError::Busy),
        "the app's half sends it again"
    );
    assert_eq!(tray.take_calls(), ["add", "add"]);
    assert_eq!(tray.desktop().pauses, 1);
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_eq!(tray.take_calls(), Vec::<&str>::new());
}

/// One refusal of a later show, or several, do not end the live update for the app.
#[test]
fn a_change_the_shell_refuses_for_a_moment_is_made_again() {
    // Refused: the change; and the add's own refusal, the icon being there; and the next change.
    for (refused, pauses) in [(1, 0), (2, 0), (3, 1), (4, 1), (5, 1)] {
        let (tray, surface) = surface();
        assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
        tray.desktop().refused = refused;
        assert_shown(&surface, 0, false, &content("Upload 2", HIDDEN));
        assert_eq!(tray.tip().as_deref(), Some("Upload 2"));
        assert_eq!(tray.desktop().pauses, pauses, "{refused}");
    }
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    tray.desktop().refused = 6;
    let show = surface.post(0, false, &content("Upload 2", HIDDEN));
    assert_eq!(show, Err(PluginError::Busy));
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_nothing_on_screen(&tray);
}

#[test]
fn a_new_icon_the_shell_refuses_for_a_moment_is_added() {
    for refused in 1..=2 {
        let (tray, surface) = surface();
        // The add; or the title behind it.
        tray.desktop().refused_after = Some((refused - 1, 1));
        assert_shown(&surface, 0, true, &content("Upload", SHOWN));
        assert_eq!(tray.tip().as_deref(), Some("Upload"));
        assert_eq!(tray.balloons(), ["App"]);
        assert_eq!(tray.desktop().pauses, 1);
    }
}

/// Its text may still be on the icon, so another live update's show clears that first.
#[test]
fn a_show_behind_a_failed_end_takes_the_old_text_away() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", SHOWN));
    assert_shown(&surface, 1, true, &content("Sync", HIDDEN));
    tray.desktop().refused = 3;
    assert!(surface.end(0).is_err());
    tray.take_calls();
    assert_shown(&surface, 1, false, &content("Sync", HIDDEN));
    assert_eq!(tray.take_calls(), ["change", "delete", "add", "change"]);
    assert_eq!(tray.balloons(), Vec::<String>::new());
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_eq!(tray.take_calls(), Vec::<&str>::new(), "it is gone already");
}

/// A show with no answer fails, and what the shell did of it all the same goes with its end.
#[test]
fn a_show_without_an_answer_is_taken_back_by_its_end() {
    for lands in [false, true] {
        let (tray, surface) = surface();
        tray.desktop().unanswered = 1;
        tray.desktop().lands_unanswered = lands;
        assert!(surface.post(0, true, &content("Upload", SHOWN)).is_err());
        assert_eq!(tray.take_calls(), ["add"], "one wait, and no bar");
        assert_eq!(tray.tip().is_some(), lands);
        assert_eq!(surface.end(0), Ok(Removal::Done));
        assert_nothing_on_screen(&tray);
    }
}

#[test]
fn a_change_without_an_answer_is_not_followed_by_a_second_wait() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    tray.take_calls();
    tray.desktop().unanswered = 1;
    assert!(surface.post(0, false, &content("Upload", HIDDEN)).is_err());
    assert_eq!(tray.take_calls(), ["change"]);
    assert_eq!(tray.desktop().pauses, 0);
}

/// Parks the next call named `call`.
fn park(tray: &FakeTray, call: &'static str) -> (Receiver<()>, Sender<()>) {
    let (entered_to, entered) = mpsc::channel();
    let (open, opened) = mpsc::channel();
    tray.desktop().gates.push(Gate {
        call,
        entered: entered_to,
        opened,
    });
    (entered, open)
}

/// Runs `work` until its call named `call`, then an end of everything, then the rest of `work`.
fn overtake<R: Send + 'static>(
    tray: &FakeTray,
    surface: Arc<Surface>,
    call: &'static str,
    work: impl FnOnce(&Surface) -> R + Send + 'static,
) -> R {
    let (entered, open) = park(tray, call);
    let worker = {
        let surface = Arc::clone(&surface);
        thread::spawn(move || work(&surface))
    };
    entered.recv_timeout(LONG).expect("the call is made");
    assert!(surface.end_all().is_ok());
    open.send(()).expect("the call waits");
    worker.join().expect("the work ends")
}

/// Its title and its bar, which the end of everything found none of, do not stay.
#[test]
fn a_show_that_an_end_overtakes_leaves_nothing() {
    for call in ["add", "change", "bar"] {
        let (tray, surface) = surface();
        let show = overtake(&tray, Arc::new(surface), call, |surface| {
            surface.post(0, true, &with_progress("Upload", 40))
        });
        assert!(show.is_err(), "{call}");
        assert_nothing_on_screen(&tray);
        if call == "add" {
            // Its title and its balloon do not show even for a moment.
            assert!(!tray.desktop().titles.contains(&"Upload".to_owned()));
        }
    }
}

#[test]
fn a_change_that_an_end_overtakes_adds_no_icon() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &with_progress("Upload", 40));
    tray.desktop().titles.clear();
    let show = overtake(&tray, Arc::new(surface), "change", |surface| {
        surface.post(0, false, &with_progress("Upload", 50))
    });
    assert!(show.is_err());
    assert_nothing_on_screen(&tray);
    assert_eq!(
        tray.desktop().titles,
        ["App", "App"],
        "only to take it back"
    );
}

/// The end of one was adding the icon again for the other.
#[test]
fn an_end_that_an_end_of_all_overtakes_leaves_nothing() {
    for (mode, call) in [
        (HIDDEN, "change"),
        (HIDDEN, "bar"),
        (SHOWN, "change"),
        (SHOWN, "delete"),
        (SHOWN, "add"),
        (SHOWN, "bar"),
    ] {
        let (tray, surface) = surface();
        for (slot, title) in [(0, "Upload"), (1, "Sync")] {
            let mut content = with_progress(title, 40);
            content.lock_screen = mode;
            assert_shown(&surface, slot, true, &content);
        }
        let _end = overtake(&tray, Arc::new(surface), call, |surface| surface.end(0));
        assert_nothing_on_screen(&tray);
    }
}

/// The title of the one that goes on lands between the two calls of the end of everything, which
/// then deletes an icon that has it.
#[test]
fn a_tooltip_that_lands_within_an_end_of_all_is_not_the_last() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    assert_shown(&surface, 1, true, &content("Sync", HIDDEN));
    let surface = Arc::new(surface);
    let (renaming, rename) = park(&tray, "change");
    let one = {
        let surface = Arc::clone(&surface);
        thread::spawn(move || surface.end(0))
    };
    renaming.recv_timeout(LONG).expect("the tooltip changes");
    let (deleting, delete) = park(&tray, "delete");
    let all = {
        let surface = Arc::clone(&surface);
        thread::spawn(move || surface.end_all())
    };
    deleting.recv_timeout(LONG).expect("the icon goes");
    rename.send(()).expect("the change waits");
    let _one = one.join().expect("the first end ends");
    delete.send(()).expect("the deletion waits");
    assert_eq!(all.join().expect("the second end ends"), Ok(Removal::Done));
    assert_nothing_on_screen(&tray);
}

/// A show has put the title that is over off the icon, so the next one leaves a balloon alone.
#[test]
fn a_show_behind_a_failed_end_makes_the_icon_good() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    assert_shown(&surface, 1, true, &content("Sync", HIDDEN));
    tray.desktop().unanswered = 1;
    assert!(surface.end(0).is_err());
    assert_shown(&surface, 1, false, &content("Sync", HIDDEN));
    assert_shown(&surface, 2, true, &content("Backup", SHOWN));
    tray.take_calls();
    assert_shown(&surface, 1, false, &content("Sync", HIDDEN));
    assert_eq!(tray.take_calls(), ["change"]);
    assert_eq!(tray.balloons(), ["App"]);
}

/// What a show took back in vain is left to the next end.
#[test]
fn an_overtaken_show_that_cannot_take_itself_back_is_ended_later() {
    let (tray, surface) = surface();
    let surface = Arc::new(surface);
    let (entered, open) = park(&tray, "add");
    let worker = {
        let surface = Arc::clone(&surface);
        thread::spawn(move || surface.post(0, true, &content("Upload", SHOWN)))
    };
    entered.recv_timeout(LONG).expect("the icon is asked for");
    assert!(surface.end_all().is_ok());
    // The add is done; everything behind it is refused.
    tray.desktop().refused_after = Some((1, 3));
    open.send(()).expect("the call waits");
    assert!(worker.join().expect("the show ends").is_err());
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_nothing_on_screen(&tray);
}

/// The icon of the next live update holds nothing that is over, so its later shows leave it, and
/// its balloon, alone.
#[test]
fn a_show_after_an_overtaken_one_keeps_its_icon() {
    let (tray, surface) = surface();
    let surface = Arc::new(surface);
    let show = overtake(&tray, Arc::clone(&surface), "add", |surface| {
        surface.post(0, true, &content("Upload", SHOWN))
    });
    assert!(show.is_err());
    assert_shown(&surface, 1, true, &content("Sync", SHOWN));
    tray.take_calls();
    assert_shown(&surface, 1, false, &content("Sync", SHOWN));
    assert_eq!(tray.take_calls(), ["change"]);
    assert_eq!(tray.balloons(), ["App"]);
}

#[test]
fn a_locked_screen_shows_nothing_of_a_hidden_one() {
    let (_, surface) = surface();
    assert!(surface.keeps_off_lock_screen());
    assert!(!surface.removes_stale_posts());
    assert_eq!(surface.open_promotion_settings(), Ok(false));
}

#[test]
fn the_icons_window_is_the_apps() {
    let (tray, surface) = surface();
    assert_shown(&surface, 0, true, &content("Upload", HIDDEN));
    assert_eq!(
        tray.desktop().icon.as_ref().map(|icon| icon.window),
        Some(APP)
    );
}
