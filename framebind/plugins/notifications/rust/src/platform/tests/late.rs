//! A post that lands after its call gave up on it.

use super::*;

/// The surface gives up on a post of `id`, which is still on its way.
fn with_a_late_show(desk: &Desk, id: u32) {
    desk.system.lock().keeps_late = true;
    assert_eq!(desk.show(id, "late").answer(), failed());
}

#[test]
fn a_late_post_after_a_clear_is_removed() {
    let desk = Desk::new();
    with_a_late_show(&desk, 1);
    assert_eq!(desk.clear().answer(), gone());
    desk.system.land_late_post();
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_late_post_after_its_remove_is_removed() {
    let desk = Desk::new();
    desk.shown(2);
    with_a_late_show(&desk, 1);
    assert_eq!(desk.remove(1).answer(), gone());
    desk.system.land_late_post();
    desk.engine.advance(1_250);
    desk.idle();
    assert_eq!(desk.system.on_screen(), [2]);
}

#[test]
fn a_late_schedule_after_a_clear_is_removed() {
    let desk = Desk::new();
    desk.system.lock().keeps_late = true;
    assert_eq!(desk.schedule(1).answer(), failed());
    assert_eq!(desk.clear().answer(), gone());
    desk.system.land_late_post();
    desk.idle();
    assert_eq!(desk.system.scheduled(), []);
}

#[test]
fn a_late_post_with_no_clear_stays() {
    let desk = Desk::new();
    assert_eq!(desk.clear().answer(), gone());
    with_a_late_show(&desk, 1);
    desk.system.take_asked();
    desk.system.land_late_post();
    desk.idle();
    assert_eq!(desk.system.on_screen(), [1]);
    assert_eq!(desk.system.take_asked(), []);
}

#[test]
fn a_late_post_whose_removal_fails_goes() {
    let desk = Desk::new();
    with_a_late_show(&desk, 1);
    assert_eq!(desk.clear().answer(), gone());
    desk.system.removals_go([Fault::Fails]);
    let removal = desk.system.hold_next_removal();
    desk.system.land_late_post();
    removal.wait_until_it_runs();
    removal.let_go();
    desk.engine.wait_for_pace_removal();
    assert_eq!(desk.system.on_screen(), [1]);
    desk.engine.advance(1_000);
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_late_post_during_a_removal_is_removed() {
    let desk = Desk::new();
    with_a_late_show(&desk, 1);
    let (gate, removed) = gate();
    desk.system.lock().removed_gate = Some(gate);
    let clear = desk.clear();
    removed.wait_until_it_runs();
    // Behind the removal, and before its answer.
    desk.system.land_late_post();
    removed.let_go();
    assert_eq!(clear.answer(), gone());
    desk.wait_until_empty();
}

#[test]
fn no_post_goes_out_beside_a_late_one() {
    let desk = Desk::new();
    with_a_late_show(&desk, 1);
    assert_eq!(desk.clear().answer(), gone());
    assert_eq!(desk.show(1, "newer").answer(), failed());
    assert_eq!(desk.schedule_behind_a_removal(1), failed());
    desk.shown(2);
    desk.system.land_late_post();
    desk.engine.advance(1_250);
    desk.idle();
    assert_eq!(desk.system.on_screen(), [2]);
    // Its answer came, so the id is free.
    desk.shown(1);
    assert_eq!(desk.system.on_screen(), [1, 2]);
}

#[test]
fn a_late_post_that_never_lands_frees_its_id() {
    let desk = Desk::new();
    with_a_late_show(&desk, 1);
    let late = desk.system.lock().late.take();
    drop(late);
    desk.shown(1);
    assert_eq!(desk.system.on_screen(), [1]);
}

#[test]
fn a_late_post_after_the_close_goes() {
    let desk = Desk::new();
    with_a_late_show(&desk, 1);
    assert_eq!(desk.clear().answer(), gone());
    desk.close();
    desk.system.land_late_post();
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}
