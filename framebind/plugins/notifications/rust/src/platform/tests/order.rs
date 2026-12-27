//! The calls in the order they came.

use super::*;
use crate::platform::{CLEAR, REMOVE};

/// Lets every call that the half runs beside a parked one go first. A half that runs one at a time
/// has none.
fn let_the_other_finish(desk: &Desk, other: &CallTicket) -> Option<Result<Vec<u8>, PluginError>> {
    (desk.engine.concurrency() > 1).then(|| other.answer())
}

/// A post is held before the engine looks at it, with a removal behind it.
fn removal_behind_a_held_post(post: impl Fn(&Desk) -> CallTicket, removal: (u32, Vec<u8>)) {
    let desk = Desk::new();
    let (came, go) = desk.engine.park_next_post();
    post(&desk);
    came.recv_timeout(HANG_GUARD).expect("the post runs");
    let removal = desk.driver.call(removal.0, removal.1);
    let early = let_the_other_finish(&desk, &removal);
    go.send(()).expect("the post waits");
    desk.driver.wait_for_calls();
    assert_eq!(early.unwrap_or_else(|| removal.answer()), gone());
    assert_eq!(
        (desk.system.on_screen(), desk.system.scheduled()),
        (vec![], vec![])
    );
}

#[test]
fn a_clear_behind_a_show_leaves_nothing() {
    removal_behind_a_held_post(|desk| desk.show(1, "late"), (CLEAR, Vec::new()));
}

#[test]
fn a_clear_behind_a_schedule_leaves_nothing() {
    removal_behind_a_held_post(|desk| desk.schedule(1), (CLEAR, Vec::new()));
}

#[test]
fn a_remove_behind_a_show_leaves_nothing() {
    removal_behind_a_held_post(|desk| desk.show(1, "late"), (REMOVE, wire::remove(at(1))));
}

#[test]
fn a_clear_waits_for_a_post_under_way() {
    let desk = Desk::new();
    let post = desk.system.hold_next_post();
    desk.show(1, "late");
    post.wait_until_it_runs();
    let clear = desk.clear();
    assert_eq!(clear.try_answer(), None);
    post.let_go();
    assert_eq!(clear.answer(), gone());
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_show_after_a_clear_stays() {
    let desk = Desk::new();
    desk.shown(1);
    let clear = desk.clear();
    desk.shown(1);
    assert_eq!(clear.answer(), gone());
    assert_eq!(desk.system.on_screen(), [1]);
}

#[test]
fn one_call_runs_at_a_time() {
    let desk = Desk::new();
    assert_eq!(desk.engine.concurrency(), 1);
    assert_eq!(desk.engine.channel().name(), crate::CHANNEL.name());
    assert!(desk.engine.channel().is_sensitive());
}

#[test]
fn a_show_first_removes_what_is_scheduled() {
    let desk = Desk::new();
    assert_eq!(desk.schedule(2).answer(), done());
    desk.system.take_asked();
    desk.shown(2);
    let asked = desk.system.take_asked();
    assert_eq!(asked, [Asked::RemoveScheduled(vec![2]), Asked::Show(2)]);
    assert_eq!(
        (desk.system.on_screen(), desk.system.scheduled()),
        (vec![2], vec![])
    );
}

#[test]
fn a_show_whose_schedule_stays_fails() {
    let desk = Desk::new();
    assert_eq!(desk.schedule(2).answer(), done());
    desk.system.lock().scheduled_faults.push_back(Fault::Fails);
    assert_eq!(desk.show(2, "now").answer(), failed());
    assert_eq!(desk.system.on_screen(), [], "the old one would come on top");
}

#[test]
fn a_schedule_leaves_what_is_on_screen() {
    let desk = Desk::new();
    desk.shown(2);
    desk.system.take_asked();
    assert_eq!(desk.schedule(2).answer(), done());
    assert_eq!(desk.system.take_asked(), [Asked::Schedule(2)]);
    assert_eq!(
        (desk.system.on_screen(), desk.system.scheduled()),
        (vec![2], vec![2])
    );
}

#[test]
fn a_remove_takes_both_of_one_id() {
    let desk = Desk::new();
    for id in [2, 3] {
        desk.shown(id);
        desk.schedule(id);
    }
    assert_eq!(desk.remove(2).answer(), gone());
    assert_eq!(
        (desk.system.on_screen(), desk.system.scheduled()),
        (vec![3], vec![3])
    );
}

#[test]
fn a_schedule_waits_for_the_second_removal() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::IsOvertaken]);
    assert_eq!(desk.clear().answer(), gone());
    desk.system.take_asked();
    let schedule = desk.schedule(1);
    // It has its turn, so the pace thread makes no removal before it.
    desk.engine.wait_for_a_waiting_schedule();
    desk.engine.advance_with_waiting(999, 1);
    assert_eq!(schedule.try_answer(), None);
    assert_eq!(desk.system.take_asked(), []);
    desk.engine.advance(1);
    assert_eq!(schedule.answer(), done());
    let asked = desk.system.take_asked();
    let own: Vec<_> = asked
        .into_iter()
        .filter(|asked| !names_others(asked))
        .collect();
    assert_eq!(own, [Asked::RemoveShown(vec![1]), Asked::Schedule(1)]);
    // What the first removal overtook is gone, and what comes now stays.
    assert_eq!(desk.system.on_screen(), []);
    desk.system.fire(1);
    desk.engine.advance(60_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.system.on_screen(), [1]);
}

/// Whether it is a removal of other ids too: the pace thread's.
fn names_others(asked: &Asked) -> bool {
    matches!(asked, Asked::RemoveShown(ids) | Asked::RemoveScheduled(ids) if ids.len() > 1)
}

#[test]
fn a_schedule_that_waits_ends_at_the_close() {
    let desk = Desk::new();
    desk.shown(1);
    assert_eq!(desk.clear().answer(), gone());
    let (call, answers) = call_by_hand(super::super::SCHEDULE, schedule_request(1), false);
    let engine = Arc::clone(&desk.engine);
    let waits = std::thread::spawn(move || engine.call(call));
    desk.engine.wait_for_a_waiting_schedule();
    desk.close();
    waits.join().expect("the call");
    assert_eq!(answers.try_recv(), Ok(Err(PluginError::HostGone)));
    assert_eq!(desk.system.scheduled(), []);
}

#[test]
fn a_clear_removes_the_scheduled_first() {
    let desk = Desk::new();
    assert_eq!(desk.clear().answer(), gone());
    let every = every_number();
    let asked = [
        Asked::RemoveScheduled(every.clone()),
        Asked::RemoveShown(every),
    ];
    assert_eq!(desk.system.take_asked(), asked);
}

#[test]
fn one_that_fires_during_a_clear_goes() {
    let desk = Desk::new();
    assert_eq!(desk.schedule(4).answer(), done());
    // It comes on screen once the clear runs, and before anything was removed.
    let (gate, held) = gate();
    desk.system.lock().scheduled_gate = Some(gate);
    let clear = desk.clear();
    held.wait_until_it_runs();
    desk.system.fire(4);
    held.let_go();
    assert_eq!(clear.answer(), gone());
    assert_eq!(desk.system.on_screen(), []);
}

/// Where the system schedules, one that was removed as it came due would come on top of the show.
#[test]
fn a_show_waits_for_what_can_cover_it() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::IsOvertaken]);
    assert_eq!(desk.remove(1).answer(), gone());
    let show = desk.show(1, "newer");
    desk.engine.wait_for_a_waiting_schedule();
    desk.engine.advance_with_waiting(999, 1);
    assert_eq!(desk.system.on_screen(), [1], "the removed one");
    desk.system.take_asked();
    desk.engine.advance(1);
    desk.driver.wait_for_calls();
    let asked = desk.system.take_asked();
    let posted = asked.iter().position(|asked| *asked == Asked::Show(1));
    let removed = asked
        .iter()
        .position(|asked| *asked == Asked::RemoveShown(vec![1]));
    assert!(removed.is_some() && removed < posted, "{asked:?}");
    desk.idle();
    assert_eq!(show.answer(), done());
    assert_eq!(desk.system.on_screen(), [1]);
}

#[test]
fn an_ordinary_show_waits_for_nothing() {
    let desk = Desk::new();
    // No time passes and nothing is asked of the system but what each show needs.
    let (gate, _abilities) = gate();
    desk.system.lock().abilities_gate = Some(gate);
    desk.shown(1);
    desk.shown(1);
    assert_eq!(desk.remove(1).answer(), gone(), "it is gone for certain");
    desk.shown(1);
    assert!(desk.system.lock().abilities_gate.is_some(), "not looked at");
    assert_eq!(desk.system.on_screen(), [1]);
}
