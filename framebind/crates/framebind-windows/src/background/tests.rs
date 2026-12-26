//! What moves the app to the background and back.

use super::*;
use crate::messages::window::WM_SIZE;

const RESTORED: usize = 0;
const MINIMIZED: usize = 1;
const LOCK: usize = 7;
const UNLOCK: usize = 8;

/// What each message of `sequence` does, in order.
fn moves<const N: usize>(sequence: [(u32, usize); N]) -> [Option<AppMove>; N] {
    moves_of(Background::new(), sequence)
}

fn moves_of<const N: usize>(
    mut background: Background,
    sequence: [(u32, usize); N],
) -> [Option<AppMove>; N] {
    sequence.map(|(msg, wparam)| background.message(msg, wparam, 0x0258_0320))
}

#[test]
fn minimising_is_a_move_to_the_background() {
    assert_eq!(
        moves([
            (WM_SIZE, MINIMIZED),
            (WM_SIZE, MINIMIZED),
            (WM_SIZE, RESTORED),
            (WM_SIZE, RESTORED),
        ]),
        [
            Some(AppMove::ToBackground),
            None,
            Some(AppMove::ToFront),
            None
        ]
    );
}

#[test]
fn a_session_lock_is_a_move_too() {
    assert_eq!(
        moves([(WM_WTSSESSION_CHANGE, LOCK), (WM_WTSSESSION_CHANGE, UNLOCK)]),
        [Some(AppMove::ToBackground), Some(AppMove::ToFront)]
    );
}

#[test]
fn both_reasons_must_end() {
    assert_eq!(
        moves([
            (WM_SIZE, MINIMIZED),
            (WM_WTSSESSION_CHANGE, LOCK),
            (WM_SIZE, RESTORED),
            (WM_WTSSESSION_CHANGE, UNLOCK),
        ]),
        [
            Some(AppMove::ToBackground),
            None,
            None,
            Some(AppMove::ToFront)
        ]
    );
}

#[test]
fn losing_the_focus_moves_nothing() {
    // WM_ACTIVATE with WA_INACTIVE, and WM_KILLFOCUS.
    assert_eq!(moves([(0x0006, 0), (0x0008, 0)]), [None, None]);
}

#[test]
fn an_unknown_change_moves_nothing() {
    // SIZE_MAXHIDE, a logon, and numbers Windows never sends.
    assert_eq!(
        moves([
            (WM_SIZE, 4),
            (WM_SIZE, usize::MAX),
            (WM_WTSSESSION_CHANGE, 5),
            (WM_WTSSESSION_CHANGE, usize::MAX),
        ]),
        [None; 4]
    );
}

#[test]
fn an_app_that_asks_masks_on_focus_loss() {
    const ACTIVE: usize = 1;
    const CLICK_ACTIVE: usize = 2;
    let strict = || Background::with_focus_rule(true);
    assert_eq!(
        moves_of(
            strict(),
            [
                (0x0006, 0),
                (0x0006, CLICK_ACTIVE),
                (0x0006, 0),
                (0x0006, ACTIVE)
            ]
        ),
        [
            Some(AppMove::ToBackground),
            Some(AppMove::ToFront),
            Some(AppMove::ToBackground),
            Some(AppMove::ToFront)
        ]
    );
    assert_eq!(
        moves_of(
            strict(),
            [
                (0x0006, 0),
                (WM_SIZE, MINIMIZED),
                (0x0006, ACTIVE),
                (WM_SIZE, RESTORED)
            ]
        ),
        [
            Some(AppMove::ToBackground),
            None,
            None,
            Some(AppMove::ToFront)
        ],
        "both reasons must end"
    );
    assert_eq!(
        moves_of(Background::with_focus_rule(false), [(0x0006, 0)]),
        [None],
        "not without the rule"
    );
}

#[test]
fn setting_the_focus_rule_keeps_what_was_recorded() {
    let mut background = Background::new();
    assert_eq!(
        background.message(WM_SIZE, MINIMIZED, 0x0258_0320),
        Some(AppMove::ToBackground)
    );
    background.set_focus_rule(true);
    assert_eq!(
        background.message(WM_SIZE, RESTORED, 0x0258_0320),
        Some(AppMove::ToFront),
        "still minimised until restored"
    );
}
