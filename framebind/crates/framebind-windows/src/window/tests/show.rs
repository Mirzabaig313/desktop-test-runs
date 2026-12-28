use super::super::*;

#[test]
fn a_shown_window_keeps_its_size() {
    // `SW_SHOW` and `SW_RESTORE`, which both keep a maximised window maximised.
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
