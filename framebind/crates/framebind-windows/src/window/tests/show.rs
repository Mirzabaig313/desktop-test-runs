//! The `ShowWindow` command for each way to show a window.

use super::super::*;

#[test]
fn a_shown_window_keeps_its_size() {
    // `SW_SHOW` leaves a maximised window maximised; `SW_RESTORE` takes a minimised one back to
    // what it was, maximised too.
    assert_eq!(show_command(ShowAs::Shown, false), 5);
    assert_eq!(show_command(ShowAs::Shown, true), 9);
}

#[test]
fn hiding_and_minimising_ignore_the_state() {
    for minimised in [false, true] {
        assert_eq!(show_command(ShowAs::Hidden, minimised), 0);
        assert_eq!(show_command(ShowAs::Minimised, minimised), 6);
    }
}
