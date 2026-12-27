//! The close, the drop and the cancel.

use super::*;
use framebind_core::plugin::HalfEvents;

use crate::platform::{ACCESS, CLEAR, MAX_CLOSE_REMOVAL_MS, REMOVE, SCHEDULE, SHOW};

#[test]
fn close_removes_nothing_and_returns_at_once() {
    let desk = Desk::new();
    desk.shown(1);
    assert_eq!(desk.schedule(2).answer(), done());
    desk.system.take_asked();
    let waits = desk.system.hold_next_removal();
    desk.close();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.system.take_asked(), [Asked::Close]);
    assert_eq!(
        (desk.system.on_screen(), desk.system.scheduled()),
        (vec![1], vec![2])
    );
    drop(waits);
}

#[test]
fn a_close_beside_a_show_returns_at_once() {
    let desk = Desk::new();
    let post = desk.system.hold_next_post();
    desk.show(1, "shown");
    post.wait_until_it_runs();
    desk.close();
    post.let_go();
    desk.driver.wait_for_calls();
    assert_eq!(desk.system.on_screen(), [1], "it was posted before the end");
}

#[test]
fn a_close_drops_the_held_answers() {
    let desk = Desk::new();
    let (call, answers) = call_by_hand(SHOW, show_request(1, "shown"), false);
    desk.engine.call(call);
    assert_eq!(desk.engine.counts(), (1, 0));
    desk.close();
    // This call is not the driver's, which would have cancelled it.
    assert_eq!(answers.try_recv(), Ok(Err(PluginError::HostGone)));
    // The clock never moved: the thread leaves with nothing to answer.
    desk.engine.wait_for_pace_end();
}

#[test]
fn a_close_tries_an_owed_clear_once_more() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    desk.close();
    assert_eq!(desk.system.on_screen(), [], "before the close returned");
}

#[test]
fn a_close_is_the_last_try() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::Fails; 9]);
    assert_eq!(desk.clear().answer(), failed());
    desk.system.take_asked();
    desk.close();
    // The clock stands still: the thread ends with no other try to wait for.
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.system.take_removals().len(), 1);
}

#[test]
fn a_close_makes_the_second_removal_now() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::IsOvertaken]);
    assert_eq!(desk.clear().answer(), gone());
    assert_eq!(desk.system.on_screen(), [1]);
    desk.close();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_close_waits_for_its_bound_at_most() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    let removal = desk.system.hold_next_removal();
    let engine = Arc::clone(&desk.engine);
    let (closed_to, closed) = mpsc::channel();
    let closer = std::thread::spawn(move || {
        engine.close();
        let _ = closed_to.send(());
    });
    removal.wait_until_it_runs();
    desk.engine.wait_for_the_closes_wait();
    // The close waits, and the pace thread for its removal.
    desk.engine
        .advance_with_waiting(MAX_CLOSE_REMOVAL_MS - 1, 2);
    assert_eq!(closed.try_recv(), Err(mpsc::TryRecvError::Empty));
    desk.engine.advance(1);
    closed.recv_timeout(HANG_GUARD).expect("the close returns");
    closer.join().expect("the close");
    // The removal goes on.
    assert_eq!(desk.system.on_screen(), [1]);
    removal.let_go();
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_close_during_a_failing_clear_tries_again() {
    let desk = Desk::new();
    desk.shown(1);
    let removal = desk.system.hold_next_removal();
    desk.system.removals_go([Fault::Fails]);
    desk.clear();
    removal.wait_until_it_runs();
    desk.driver.close();
    removal.let_go();
    desk.driver.wait_for_hooks();
    assert_eq!(desk.system.on_screen(), [], "before the close returned");
}

#[test]
fn a_close_beside_a_stuck_show_clears() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    let post = desk.system.hold_next_post();
    desk.show(2, "newer");
    post.wait_until_it_runs();
    desk.close();
    assert_eq!(desk.system.on_screen(), []);
    post.let_go();
    desk.driver.wait_for_calls();
}

#[test]
fn a_show_not_yet_posted_at_the_close_is_not() {
    let desk = Desk::new();
    let (came, go) = desk.engine.park_next_post();
    desk.show(1, "shown");
    came.recv_timeout(HANG_GUARD).expect("the show runs");
    desk.close();
    go.send(()).expect("the show waits");
    desk.driver.wait_for_calls();
    assert_eq!(desk.system.take_asked(), [Asked::Close]);
}

#[test]
fn a_closed_engine_posts_and_asks_nothing() {
    let desk = Desk::new();
    desk.engine.close();
    assert_eq!(desk.system.take_asked(), [Asked::Close]);
    assert_eq!(desk.call(ACCESS).answer(), Err(PluginError::HostGone));
    assert_eq!(desk.show(1, "shown").answer(), Err(PluginError::HostGone));
    assert_eq!(desk.schedule(1).answer(), Err(PluginError::HostGone));
    assert_eq!(desk.system.take_asked(), []);
}

#[test]
fn a_clear_after_the_close_is_made() {
    for (method, payload) in [(CLEAR, Vec::new()), (REMOVE, wire::remove(at(1)))] {
        let desk = Desk::new();
        desk.shown(1);
        desk.engine.close();
        let (call, answers) = call_by_hand(method, payload, false);
        desk.engine.call(call);
        assert_eq!(answers.try_recv(), Ok(Err(PluginError::HostGone)));
        desk.idle();
        assert_eq!(desk.system.on_screen(), [], "method {method}");
    }
}

/// It waits for the pace thread's removal when the close comes, and never gets its turn.
#[test]
fn a_clear_refused_its_turn_is_made() {
    let desk = Desk::new();
    desk.shown(1);
    assert_eq!(desk.remove(2).answer(), gone());
    // The pace thread removes id 1's late post, and is held there.
    desk.system.lock().keeps_late = true;
    assert_eq!(desk.show(3, "late").answer(), failed());
    assert_eq!(desk.remove(3).answer(), gone());
    let pace = desk.system.hold_next_removal();
    desk.system.land_late_post();
    pace.wait_until_it_runs();
    let (call, answers) = call_by_hand(CLEAR, Vec::new(), false);
    let engine = Arc::clone(&desk.engine);
    let clear = std::thread::spawn(move || engine.call(call));
    desk.engine.wait_for_removals_of(1, 1);
    let closer = Arc::clone(&desk.engine);
    let close = std::thread::spawn(move || closer.close());
    let answer = answers.recv_timeout(HANG_GUARD).expect("an answer");
    assert_eq!(answer, Err(PluginError::HostGone));
    clear.join().expect("the clear");
    pace.let_go();
    close.join().expect("the close");
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_clear_in_the_hosts_queue_is_made() {
    for (method, payload) in [(CLEAR, Vec::new()), (REMOVE, wire::remove(at(1)))] {
        let desk = Desk::new();
        desk.shown(1);
        let post = desk.system.hold_next_post();
        desk.show(2, "shown");
        post.wait_until_it_runs();
        let queued = desk.driver.call(method, payload);
        desk.close();
        assert_eq!(queued.answer(), Err(PluginError::HostGone));
        assert_eq!(desk.system.on_screen(), [], "before the close returned");
        post.let_go();
        desk.idle();
        let left: &[u32] = if method == CLEAR { &[] } else { &[2] };
        assert_eq!(desk.system.on_screen(), left, "the show was made before it");
    }
}

#[test]
fn another_call_in_the_hosts_queue_does_nothing() {
    let desk = Desk::new();
    desk.shown(1);
    let bad = [
        (SHOW, show_request(2, "shown")),
        (REMOVE, vec![1]),
        (REMOVE, 24_u32.to_le_bytes().to_vec()),
        (CLEAR, vec![0]),
        (99, Vec::new()),
    ];
    for (method, payload) in bad {
        desk.engine.unrun(call_by_hand(method, payload, true).0);
    }
    desk.system.take_asked();
    desk.close();
    assert_eq!(desk.system.take_asked(), [Asked::Close]);
}

#[test]
fn a_close_takes_the_screen_before_a_slow_schedule() {
    let desk = Desk::new();
    desk.shown(1);
    // The clear hangs at what is scheduled when the close comes.
    let (gate, scheduled) = gate();
    desk.system.lock().scheduled_gate = Some(gate);
    desk.clear();
    scheduled.wait_until_it_runs();
    desk.close();
    assert_eq!(desk.system.on_screen(), [], "before the close returned");
    scheduled.let_go();
}

#[test]
fn a_closing_engine_takes_the_screen_first() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    let (gate, scheduled) = gate();
    {
        let mut inside = desk.system.lock();
        inside.scheduled_faults.push_back(Fault::Fails);
        inside.asked.clear();
    }
    // The clear failed whole, and its scheduled part is slow at the close.
    assert_eq!(desk.clear().answer(), failed());
    desk.shown_again_as_old(1);
    desk.system.lock().scheduled_gate = Some(gate);
    let engine = Arc::clone(&desk.engine);
    let close = std::thread::spawn(move || engine.close());
    scheduled.wait_until_it_runs();
    assert_eq!(
        desk.system.on_screen(),
        [],
        "the slow part has not answered"
    );
    scheduled.let_go();
    close.join().expect("the close");
}

#[test]
fn the_surface_hears_of_the_close_first() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    desk.system.take_asked();
    desk.close();
    assert_eq!(desk.system.take_asked()[0], Asked::Close);
    desk.engine.close();
    let closes = desk.system.take_asked().contains(&Asked::Close);
    assert!(!closes, "once");
}

/// The end of the taps waits for the removal, so that one has to be under way before it.
#[test]
fn the_owed_clear_waits_for_no_other_end() {
    let desk = Desk::new();
    desk.shown(1);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    desk.driver.listen();
    desk.driver.wait_for_hooks();
    let removal = desk.system.hold_next_removal();
    let (gate, stop) = gate();
    desk.system.lock().stop_taps_gate = Some(gate);
    desk.driver.close();
    stop.wait_until_it_runs();
    removal.wait_until_it_runs();
    removal.let_go();
    stop.let_go();
    desk.driver.wait_for_hooks();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_panic_at_the_close_ends_no_removal() {
    for of_close in [true, false] {
        let desk = Desk::new();
        desk.shown(1);
        desk.system.removals_go([Fault::Fails]);
        assert_eq!(desk.clear().answer(), failed());
        desk.engine.listen(HalfEvents::new(Arc::new(|_, _| {})));
        {
            let mut inside = desk.system.lock();
            inside.close_panics = of_close;
            inside.stop_taps_panics = !of_close;
        }
        let engine = Arc::clone(&desk.engine);
        let close = std::thread::spawn(move || engine.close());
        assert!(close.join().is_err(), "the panic goes on");
        assert_eq!(desk.system.on_screen(), [], "after the removal's time");
    }
}

#[test]
fn a_panic_at_the_drop_is_caught() {
    let system = System::new();
    let surface = Arc::clone(&system);
    let engine = NoticeEngine::new(|_| surface);
    engine.listen(HalfEvents::new(Arc::new(|_, _| {})));
    {
        let mut inside = system.lock();
        inside.close_panics = true;
        inside.stop_taps_panics = true;
    }
    drop(engine);
    let ends = [Asked::StartTaps, Asked::Close, Asked::StopTaps];
    assert_eq!(system.take_asked(), ends);
}

#[test]
fn a_post_whose_turn_the_close_finds_is_none() {
    let desk = Desk::new();
    let (gate, abilities) = gate();
    desk.system.lock().abilities_gate = Some(gate);
    let (call, answers) = call_by_hand(SCHEDULE, schedule_request(1), false);
    let engine = Arc::clone(&desk.engine);
    let schedule = std::thread::spawn(move || engine.call(call));
    abilities.wait_until_it_runs();
    desk.engine.close();
    abilities.let_go();
    schedule.join().expect("the schedule");
    assert_eq!(answers.try_recv(), Ok(Err(PluginError::HostGone)));
    assert_eq!(desk.system.take_asked(), [Asked::Close]);
}

#[test]
fn a_show_taken_after_the_close_holds_no_answer() {
    let desk = Desk::new();
    let post = desk.system.hold_next_post();
    let (call, answers) = call_by_hand(SHOW, show_request(1, "shown"), false);
    let engine = Arc::clone(&desk.engine);
    let show = std::thread::spawn(move || engine.call(call));
    post.wait_until_it_runs();
    desk.engine.close();
    post.let_go();
    show.join().expect("the show");
    assert_eq!(answers.try_recv(), Ok(Err(PluginError::HostGone)));
    assert_eq!(desk.engine.counts(), (0, 0));
    desk.engine.wait_for_pace_end();
}

#[test]
fn a_drop_with_no_close_makes_the_owed_clear() {
    let system = System::new();
    let surface = Arc::clone(&system);
    let engine = testing::engine_with_held_clock(|_| surface);
    system.lock().shown[1] = Some(Notice {
        title: "an earlier run's".to_owned(),
        text: None,
    });
    system.removals_go([Fault::Fails]);
    let (call, answers) = call_by_hand(CLEAR, Vec::new(), false);
    engine.call(call);
    assert_eq!(answers.try_recv(), Ok(failed()));
    let removal = system.hold_next_removal();
    let shared = Arc::downgrade(&engine.shared);
    // It waits for nothing: the removal is held.
    drop(engine);
    removal.wait_until_it_runs();
    removal.let_go();
    while shared.strong_count() > 0 {
        std::thread::yield_now();
    }
    assert_eq!(system.on_screen(), []);
}

/// The real clock, which every other test leaves out.
#[test]
fn a_close_ends_on_the_real_clock() {
    let system = System::new();
    let surface = Arc::clone(&system);
    let engine = Arc::new(NoticeEngine::new(|_| surface));
    let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
    system.removals_go([Fault::Fails]);
    assert_eq!(driver.call(CLEAR, Vec::new()).answer(), failed());
    let removal = system.hold_next_removal();
    driver.close();
    removal.wait_until_it_runs();
    driver.wait_for_hooks();
    removal.let_go();
}

#[test]
fn a_cancel_returns_while_the_surface_blocks() {
    let desk = Desk::new();
    let post = desk.system.hold_next_post();
    let show = desk.show(1, "shown");
    post.wait_until_it_runs();
    desk.driver.cancel(&show);
    desk.driver.wait_for_hooks();
    post.let_go();
    desk.driver.wait_for_calls();
    assert_eq!(desk.clear().answer(), gone());
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_show_cancelled_before_its_post_posts_nothing() {
    let desk = Desk::new();
    let (call, _answers) = call_by_hand(SHOW, show_request(1, "shown"), true);
    desk.engine.call(call);
    assert_eq!(desk.system.take_asked(), []);
}

#[test]
fn a_cancelled_clear_still_clears() {
    let desk = Desk::new();
    desk.shown(1);
    let (call, _answers) = call_by_hand(CLEAR, Vec::new(), true);
    desk.engine.call(call);
    assert_eq!(desk.system.on_screen(), []);
}
