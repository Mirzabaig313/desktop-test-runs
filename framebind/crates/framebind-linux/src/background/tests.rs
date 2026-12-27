use framebind_host::driver::testing::FRAME_NS;
use framebind_host::vsync_arm::NextWake;

use super::*;
use crate::test_support::gallery;
use PlaceEvent::{Focused, KeyboardGone, Pressed, SessionLocked, Suspended};

/// The moves `events` make, one after the other.
fn moves(masks_on_focus_loss: bool, events: &[PlaceEvent]) -> Vec<Option<AppMove>> {
    let mut background = Background::new(masks_on_focus_loss);
    let moves = events.iter().map(|event| background.happened(*event));
    moves.collect()
}

const AWAY: Option<AppMove> = Some(AppMove::ToBackground);
const BACK: Option<AppMove> = Some(AppMove::ToFront);

#[test]
fn a_suspended_window_is_in_the_background() {
    let events = [Suspended(true), Suspended(true), Suspended(false)];
    assert_eq!(moves(false, &events), [AWAY, None, BACK]);
}

#[test]
fn a_locked_session_is_too() {
    let events = [SessionLocked(true), SessionLocked(false)];
    assert_eq!(moves(false, &events), [AWAY, BACK]);
}

/// A lock usually hides the window as well, in either order: one move, and the app is back only
/// once both are over.
#[test]
fn two_reasons_make_one_move() {
    let events = [
        SessionLocked(true),
        Suspended(true),
        SessionLocked(false),
        Suspended(false),
    ];
    assert_eq!(moves(false, &events), [AWAY, None, None, BACK]);
}

#[test]
fn focus_loss_counts_only_with_the_option() {
    let events = [Focused(false), Focused(true)];
    assert_eq!(moves(false, &events), [None, None]);
    assert_eq!(moves(true, &events), [AWAY, BACK]);
}

/// A click that was on its way when the lock was told brings the app back too early, on a desktop
/// that tells of a lock once. The lock screen then takes the keyboard, and that hides the app again;
/// a later loss of the focus is one as any other.
#[test]
fn a_press_before_the_lock_screen_does_not_undo_the_lock() {
    let events = [
        SessionLocked(true),
        Pressed,
        Focused(false),
        Focused(true),
        Focused(false),
    ];
    assert_eq!(moves(false, &events), [AWAY, BACK, AWAY, BACK, None]);
    // The keyboard left first: the press is the user's, back from the lock screen.
    let events = [SessionLocked(true), Focused(false), Pressed, Focused(false)];
    assert_eq!(moves(false, &events), [AWAY, None, BACK, None]);
    let events = [
        SessionLocked(true),
        Pressed,
        SessionLocked(false),
        Focused(false),
    ];
    assert_eq!(moves(false, &events), [AWAY, BACK, None, None]);
}

/// A keyboard taken off a tablet sends no enter again: touches alone must bring the app back.
#[test]
fn a_lost_keyboard_ends_the_lost_focus() {
    let events = [Focused(false), KeyboardGone, KeyboardGone];
    assert_eq!(moves(true, &events), [AWAY, BACK, None]);
    let locked = [SessionLocked(true), KeyboardGone];
    assert_eq!(moves(true, &locked), [AWAY, None], "no word on the lock");
}

/// A configure that says suspended leaves the driver's own word alone, so that the move after it
/// finds something to do.
#[test]
fn a_suspended_configure_leaves_the_move_to_the_background() {
    let mut driver = gallery().driver;
    let asked = |suspended| Configure {
        width: 800,
        height: 600,
        suspended,
        ..Configure::default()
    };
    assert!(!in_its_place(asked(true), &driver).suspended);
    assert_eq!(driver.set_background(true, FRAME_NS), NextWake::Nothing);
    assert!(in_its_place(asked(false), &driver).suspended, "until told");
}

/// A window opens before the keyboard comes to it.
#[test]
fn a_new_window_has_not_lost_the_focus() {
    let mut background = Background::new(true);
    assert_eq!(background.happened(Suspended(false)), None);
}

/// `swaylock` and its like never say that the session was unlocked.
#[test]
fn input_in_the_window_ends_a_lock() {
    for input in [Focused(true), Pressed] {
        let events = [SessionLocked(true), input, SessionLocked(true)];
        assert_eq!(moves(false, &events), [AWAY, BACK, AWAY], "{input:?}");
    }
    // The keyboard goes to the lock screen: no sign of an unlocked session.
    let events = [SessionLocked(true), Focused(false)];
    assert_eq!(moves(false, &events), [AWAY, None]);
}

#[test]
fn a_press_shows_no_suspended_window() {
    let events = [Suspended(true), SessionLocked(true), Pressed];
    assert_eq!(moves(false, &events), [AWAY, None, None]);
}

#[test]
fn a_few_ticks_draw_the_masked_frame() {
    let mut background = Background::new(false);
    assert!(!background.take_masked_tick(), "not in the foreground");
    background.happened(Suspended(true));
    for tick in 0..MAX_MASKED_TICKS {
        assert!(background.wants_masked_tick());
        assert!(background.take_masked_tick(), "tick {tick}");
    }
    assert!(!background.wants_masked_tick(), "and then the app rests");
    assert!(!background.take_masked_tick());
    background.happened(Suspended(false));
    background.happened(Suspended(true));
    assert!(background.take_masked_tick(), "each move anew");
    background.happened(Suspended(false));
    assert!(!background.wants_masked_tick(), "the return ends them");
}
