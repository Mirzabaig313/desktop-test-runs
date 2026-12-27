//! What a clear and a remove owe until they hold, and what they never reach.

use super::*;

/// A clear that failed, with `id` on screen from before it.
fn after_a_failed_clear(id: u32) -> Desk {
    let desk = Desk::new();
    desk.shown(id);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    assert_eq!(desk.system.on_screen(), [id]);
    desk.system.take_asked();
    desk
}

#[test]
fn a_failed_clear_is_made_again() {
    let desk = after_a_failed_clear(1);
    // The show's answer waits for longer, so the pace thread is there.
    desk.engine.advance_and_look(999);
    assert_eq!(desk.system.take_removals(), Vec::<Vec<u32>>::new());
    desk.engine.advance_and_look(1);
    assert_eq!(desk.system.take_removals(), [every_number()]);
    assert_eq!(desk.system.on_screen(), []);
    desk.engine.advance_and_look(1_000);
    let second = [Asked::RemoveShown(vec![1])];
    assert_eq!(
        desk.system.take_asked(),
        second,
        "its post could have come behind it"
    );
    desk.engine.advance(60_000);
    desk.idle();
    assert_eq!(desk.system.take_asked(), [], "it held, so it is over");
}

#[test]
fn removes_put_off_no_failed_clear() {
    let desk = after_a_failed_clear(1);
    desk.engine.advance_and_look(900);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.remove(5).answer(), failed());
    desk.engine.advance_and_look(100);
    assert_eq!(desk.system.on_screen(), [], "a second after the clear");
}

#[test]
fn a_new_failure_brings_a_far_try_forward() {
    let desk = Desk::new();
    desk.system.removals_go([Fault::Fails; 7]);
    assert_eq!(desk.clear().answer(), failed());
    for seconds in [1, 2, 4, 8, 16] {
        desk.engine.advance_and_look(seconds * 1_000);
    }
    // The next try is 32 s away.
    assert_eq!(desk.remove(5).answer(), failed());
    desk.system.take_asked();
    desk.engine.advance_and_look(1_000);
    assert_eq!(desk.system.take_removals(), [every_number()]);
}

#[test]
fn a_removal_that_missed_a_post_is_made_twice() {
    let desk = Desk::new();
    desk.shown(1);
    assert_eq!(desk.schedule(2).answer(), done());
    desk.system.removals_go([Fault::Misses]);
    desk.system.lock().scheduled_faults.push_back(Fault::Misses);
    assert_eq!(desk.clear().answer(), gone());
    assert_eq!(
        desk.system.on_screen(),
        [1],
        "the system said that it is done"
    );
    desk.engine.advance_and_look(999);
    assert_eq!(
        (desk.system.on_screen(), desk.system.scheduled()),
        (vec![1], vec![2])
    );
    desk.idle();
    assert_eq!(
        (desk.system.on_screen(), desk.system.scheduled()),
        (vec![], vec![])
    );
    // Nothing was posted since, so the next one proves enough.
    desk.system.take_asked();
    assert_eq!(desk.clear().answer(), gone());
    desk.idle();
    assert_eq!(desk.system.take_removals().len(), 1);
}

#[test]
fn a_failed_post_counts_as_one() {
    let desk = Desk::new();
    let failed_post = Err(SurfaceError::Failed);
    desk.system.lock().answers.push_back(failed_post);
    assert_eq!(desk.show(1, "failed").answer(), failed());
    assert_eq!(desk.clear().answer(), gone());
    // It lands all the same, and the surface said nothing.
    desk.shown_again_as_old(1);
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_newer_show_leaves_the_schedules_second_removal() {
    let desk = Desk::new();
    assert_eq!(desk.schedule(1).answer(), done());
    desk.system.lock().scheduled_faults.push_back(Fault::Misses);
    assert_eq!(desk.clear().answer(), gone());
    desk.system.lock().scheduled_faults.push_back(Fault::Misses);
    desk.shown(1);
    assert_eq!(desk.system.scheduled(), [1], "it would come on top later");
    desk.idle();
    assert_eq!(
        (desk.system.on_screen(), desk.system.scheduled()),
        (vec![1], vec![])
    );
}

#[test]
fn a_failing_clear_is_tried_less_often() {
    let desk = Desk::new();
    desk.system.removals_go([Fault::Fails; 9]);
    assert_eq!(desk.clear().answer(), failed());
    desk.system.take_asked();
    for seconds in [1, 2, 4, 8, 16, 32, 60, 60] {
        desk.engine.advance_and_look(seconds * 1_000 - 1);
        assert_eq!(desk.system.take_asked(), [], "within {seconds} s");
        desk.engine.advance_and_look(1);
        assert_eq!(desk.system.take_removals().len(), 1, "after {seconds} s");
    }
    desk.engine.advance(60_000);
    desk.idle();
    // The waits begin again with the next clear.
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    desk.engine.advance(1_000);
    desk.idle();
}

#[test]
fn a_clear_reaches_an_earlier_run() {
    let system = System::new();
    let first = Desk::on(Arc::clone(&system));
    first.shown(7);
    assert_eq!(first.schedule(9).answer(), done());
    first.close();
    let second = Desk::on(Arc::clone(&system));
    assert_eq!(second.clear().answer(), gone());
    assert_eq!((system.on_screen(), system.scheduled()), (vec![], vec![]));
}

#[test]
fn a_failed_clear_reaches_an_earlier_run() {
    let system = System::new();
    let first = Desk::on(Arc::clone(&system));
    first.shown(7);
    first.close();
    let second = Desk::on(Arc::clone(&system));
    system.removals_go([Fault::Fails]);
    assert_eq!(second.clear().answer(), failed());
    second.engine.advance(1_000);
    second.idle();
    assert_eq!(system.on_screen(), []);
}

#[test]
fn a_new_run_removes_nothing_by_itself() {
    let system = System::new();
    let first = Desk::on(Arc::clone(&system));
    first.shown(7);
    first.close();
    let second = Desk::on(Arc::clone(&system));
    second.shown(8);
    assert_eq!(system.on_screen(), [7, 8]);
}

#[test]
fn a_failed_clear_spares_a_newer_show() {
    let desk = after_a_failed_clear(1);
    desk.system.removals_go([Fault::Fails]);
    let removal = desk.system.hold_next_removal();
    desk.shown(3);
    removal.wait_until_it_runs();
    removal.let_go();
    desk.engine.wait_for_pace_removal();
    desk.engine.advance_and_look(2_000);
    let removals = desk.system.take_removals();
    assert_eq!(removals, vec![all_but(3); 2]);
    assert_eq!(desk.system.on_screen(), [3]);
}

#[test]
fn a_newer_show_of_the_same_id_stays() {
    let desk = after_a_failed_clear(1);
    desk.shown(1);
    desk.engine.advance(1_250);
    desk.idle();
    assert_eq!(desk.system.take_removals(), [all_but(1)]);
    assert_eq!(desk.system.on_screen(), [1]);
}

#[test]
fn a_taken_show_has_the_clear_tried_at_once() {
    let desk = after_a_failed_clear(1);
    let removal = desk.system.hold_next_removal();
    desk.shown(3);
    // The clock stands still.
    removal.wait_until_it_runs();
    removal.let_go();
    desk.engine.wait_for_pace_removal();
    assert_eq!(desk.system.on_screen(), [3]);
}

#[test]
fn a_show_that_posts_nothing_pays_no_debt() {
    let off = [
        Ok(PostAnswer::NotificationsOff),
        Ok(PostAnswer::ChannelOff),
        Err(SurfaceError::Failed),
    ];
    for answer in off {
        let desk = after_a_failed_clear(1);
        desk.system.lock().answers.push_back(answer);
        desk.shown(1);
        assert_eq!(desk.system.on_screen(), [1], "from before the clear");
        desk.engine.advance_and_look(1_000);
        assert_eq!(desk.system.on_screen(), [], "{answer:?}");
    }
}

#[test]
fn a_failed_clear_spares_a_newer_schedule() {
    let desk = after_a_failed_clear(3);
    assert_eq!(desk.schedule_behind_a_removal(3), done());
    desk.system.fire(3);
    desk.idle();
    let asked = desk.system.take_asked();
    let at = asked.iter().position(|asked| *asked == Asked::Schedule(3));
    let (before, after) = asked.split_at(at.expect("the schedule"));
    // What it had scheduled went with the clear.
    let of_its_own = vec![Asked::RemoveShown(vec![3]); 2];
    assert_eq!(before, of_its_own, "its id owes nothing first");
    let names_it = |asked: &Asked| match asked {
        Asked::RemoveShown(ids) | Asked::RemoveScheduled(ids) => ids.contains(&3),
        _ => false,
    };
    assert!(!after.iter().any(names_it), "{after:?}");
    assert_eq!(desk.system.on_screen(), [3]);
}

#[test]
fn a_schedule_whose_id_still_owes_fails() {
    let desk = after_a_failed_clear(3);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.schedule(3).answer(), failed());
    assert_eq!(desk.system.scheduled(), []);
    desk.engine.advance_and_look(1_000);
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn two_clears_leave_nothing() {
    let desk = after_a_failed_clear(1);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    assert_eq!(desk.clear().answer(), gone());
    assert_eq!(desk.system.on_screen(), []);
    desk.system.take_asked();
    desk.idle();
    let second = [Asked::RemoveShown(vec![1])];
    assert_eq!(desk.system.take_asked(), second, "the last one held");
}

#[test]
fn a_failed_remove_is_made_again() {
    let desk = Desk::new();
    desk.shown(1);
    desk.shown(2);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.remove(1).answer(), failed());
    desk.system.take_asked();
    desk.engine.advance_and_look(1_000);
    assert_eq!(desk.system.take_removals(), [vec![1]]);
    assert_eq!(desk.system.on_screen(), [2]);
}

#[test]
fn a_removal_only_asked_for_is_made_twice() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::IsOvertaken; 9]);
    assert_eq!(
        desk.clear().answer(),
        gone(),
        "it does not hold the answer back"
    );
    desk.system.take_asked();
    desk.engine.advance_and_look(999);
    assert_eq!(desk.system.take_asked(), []);
    desk.engine.advance_and_look(1);
    let second = [Asked::RemoveShown(every_number())];
    assert_eq!(
        desk.system.take_asked(),
        second,
        "the scheduled ones are gone"
    );
    desk.engine.advance(60_000);
    desk.idle();
    assert_eq!(desk.system.take_asked(), [], "no third");
}

#[test]
fn a_second_removal_takes_the_overtaken_post() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::IsOvertaken]);
    assert_eq!(desk.remove(1).answer(), gone());
    assert_eq!(desk.system.on_screen(), [1]);
    desk.engine.advance_and_look(1_000);
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_second_removal_spares_a_newer_show() {
    let desk = Desk::new();
    desk.system.lock().abilities.schedules_while_closed = false;
    desk.shown(1);
    desk.shown(2);
    desk.system.removals_go([Fault::IsOvertaken]);
    assert_eq!(desk.clear().answer(), gone());
    desk.shown(2);
    desk.engine.advance_and_look(1_000);
    assert_eq!(desk.system.on_screen(), [2]);
}

#[test]
fn a_second_removal_that_fails_is_made_again() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::IsOvertaken, Fault::Fails]);
    assert_eq!(desk.remove(1).answer(), gone());
    desk.engine.advance_and_look(1_000);
    assert_eq!(desk.system.on_screen(), [1]);
    desk.engine.advance(1_000);
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_schedule_that_stays_keeps_the_debt_whole() {
    let desk = Desk::new();
    assert_eq!(desk.schedule(5).answer(), done());
    desk.system.lock().scheduled_faults.push_back(Fault::Fails);
    assert_eq!(desk.clear().answer(), failed());
    // It comes on screen after that was swept.
    desk.system.fire(5);
    desk.engine.advance(1_000);
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_panicking_removal_is_made_again() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::Panics, Fault::Panics]);
    assert_eq!(desk.clear().answer(), failed());
    desk.engine.advance_and_look(1_000);
    assert_eq!(desk.system.on_screen(), [1]);
    desk.engine.advance(2_000);
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}
