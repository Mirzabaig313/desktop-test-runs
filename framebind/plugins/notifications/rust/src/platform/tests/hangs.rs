//! A surface that hangs or panics, and threads that the system does not start.

use super::*;
use crate::platform::{ABILITIES, MAX_SURFACE_CALL_MS, REQUEST_ACCESS};

#[test]
fn a_clear_runs_beside_a_hanging_show() {
    let desk = Desk::new();
    desk.shown(1);
    let post = desk.system.hold_next_post();
    let show = desk.show(2, "hangs");
    post.wait_until_it_runs();
    let clear = desk.clear();
    desk.engine.advance(MAX_SURFACE_CALL_MS - 1);
    assert_eq!(show.try_answer(), None);
    desk.engine.advance(1);
    assert_eq!(show.answer(), failed());
    assert_eq!(clear.answer(), gone());
    assert_eq!(desk.system.on_screen(), []);
    // The post lands behind the clear, and behind the second removal too.
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    post.let_go();
    desk.wait_until_it_showed(2);
    desk.wait_until_empty();
}

#[test]
fn no_post_goes_out_beside_a_hanging_removal() {
    let desk = Desk::new();
    let removal = desk.system.hold_next_removal();
    let clear = desk.clear();
    removal.wait_until_it_runs();
    desk.engine.advance(MAX_SURFACE_CALL_MS);
    assert_eq!(clear.answer(), failed());
    // The removal that hangs could take it away.
    assert_eq!(desk.show(1, "newer").answer(), failed());
    desk.call(ABILITIES).answer().expect("the abilities");
    desk.system.take_asked();
    removal.let_go();
    // The system answers again, so the clear is made at once.
    let start = std::time::Instant::now();
    let mut removals = Vec::new();
    while removals.len() < 2 {
        assert!(start.elapsed() < HANG_GUARD, "the clear waits for its time");
        removals.extend(desk.system.take_removals());
    }
    desk.idle();
    desk.idle();
    desk.shown(1);
    assert_eq!(desk.system.on_screen(), [1]);
}

#[test]
fn a_removal_that_never_returns_stops_no_post() {
    let desk = Desk::new();
    let removal = desk.system.hold_next_removal();
    let clear = desk.clear();
    removal.wait_until_it_runs();
    desk.engine.advance(MAX_SURFACE_CALL_MS);
    assert_eq!(clear.answer(), failed());
    desk.engine.advance(59_999);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.show(1, "newer").answer(), failed());
    desk.engine.advance(1);
    desk.shown(1);
    assert_eq!(desk.system.on_screen(), [1]);
    removal.let_go();
}

#[test]
fn a_hanging_show_holds_its_own_id() {
    let desk = Desk::new();
    let post = desk.system.hold_next_post();
    let show = desk.show(2, "hangs");
    post.wait_until_it_runs();
    desk.engine.advance(MAX_SURFACE_CALL_MS);
    assert_eq!(show.answer(), failed());
    assert_eq!(desk.show(2, "newer").answer(), failed());
    desk.shown(1);
    assert_eq!(desk.system.on_screen(), [1]);
    post.let_go();
}

#[test]
fn a_hanging_show_holds_its_id_without_its_late() {
    let desk = Desk::new();
    desk.system.lock().drops_late_first = true;
    let post = desk.system.hold_next_post();
    let show = desk.show(2, "hangs");
    post.wait_until_it_runs();
    desk.engine.advance(MAX_SURFACE_CALL_MS);
    assert_eq!(show.answer(), failed());
    assert_eq!(desk.clear().answer(), gone());
    assert_eq!(
        desk.show(2, "newer").answer(),
        failed(),
        "the old one would replace it"
    );
    post.let_go();
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
    desk.shown(2);
    assert_eq!(desk.system.on_screen(), [2]);
}

#[test]
fn hanging_posts_leave_room_for_a_clear() {
    let desk = Desk::new();
    let mut hanging = Vec::new();
    for id in 1..=2 {
        let post = desk.system.hold_next_post();
        let show = desk.show(id, "hangs");
        post.wait_until_it_runs();
        desk.engine.advance(MAX_SURFACE_CALL_MS);
        assert_eq!(show.answer(), failed());
        hanging.push(post);
    }
    assert_eq!(desk.show(3, "no third").answer(), failed());
    assert_eq!(desk.clear().answer(), gone());
    for post in hanging {
        post.let_go();
    }
    while desk.engine.counts().1 > 0 {
        std::thread::yield_now();
    }
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_show_given_up_on_posts_nothing() {
    let desk = Desk::new();
    let (gate, held) = gate();
    desk.system.lock().scheduled_gate = Some(gate);
    let show = desk.show(1, "hangs");
    held.wait_until_it_runs();
    desk.engine.advance(MAX_SURFACE_CALL_MS);
    assert_eq!(show.answer(), failed());
    held.let_go();
    // The next post runs once the hanging one is over.
    while desk.engine.counts().1 > 0 {
        std::thread::yield_now();
    }
    assert_eq!(desk.system.take_asked(), [Asked::RemoveScheduled(vec![1])]);
}

#[test]
fn a_hanging_clear_is_made_again() {
    let desk = Desk::new();
    desk.shown(1);
    let removal = desk.system.hold_next_removal();
    let clear = desk.clear();
    removal.wait_until_it_runs();
    desk.engine.advance(MAX_SURFACE_CALL_MS);
    assert_eq!(clear.answer(), failed());
    // It is made on a thread of its own, beside the one that hangs.
    desk.engine.advance(1_000);
    desk.wait_until_empty();
    removal.let_go();
    desk.idle();
}

#[test]
fn four_hanging_calls_are_the_most() {
    let desk = Desk::new();
    desk.shown(1);
    let hanging: Vec<Held> = (0..4).map(|_| desk.system.hold_next_removal()).collect();
    let clear = desk.clear();
    // The clear hangs, and then each try of the pace thread.
    for removal in &hanging {
        while removal.came.try_recv().is_err() {
            desk.engine.advance(MAX_SURFACE_CALL_MS);
            std::thread::sleep(Duration::from_micros(100));
        }
    }
    desk.engine.advance(MAX_SURFACE_CALL_MS);
    assert_eq!(clear.answer(), failed());
    desk.engine.wait_for_pace_removal();
    desk.system.take_asked();
    assert_eq!(desk.clear().answer(), failed());
    assert_eq!(desk.system.take_asked(), [], "no fifth thread");
    assert_eq!(desk.engine.counts().1, 4);
    for removal in &hanging {
        removal.let_go();
    }
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_panic_is_a_failed_call() {
    let desk = Desk::new();
    desk.system.lock().panics_after_post = true;
    assert_eq!(desk.show(1, "panics").answer(), failed());
    assert_eq!(desk.clear().answer(), gone());
    assert_eq!(desk.system.on_screen(), []);
    desk.shown(1);
    assert_eq!(desk.system.on_screen(), [1], "the engine goes on");
}

#[test]
fn a_hanging_question_is_answered() {
    let desk = Desk::new();
    let (gate, held) = gate();
    desk.system.lock().question_gate = Some(gate);
    let question = desk.call(REQUEST_ACCESS);
    held.wait_until_it_runs();
    desk.engine.advance(MAX_SURFACE_CALL_MS);
    assert_eq!(question.answer(), failed());
    assert_eq!(desk.clear().answer(), gone());
    held.let_go();
}

#[test]
fn a_clear_with_no_thread_runs_on_its_own() {
    let desk = Desk::new();
    desk.shown(1);
    desk.engine.refuse_threads(true);
    assert_eq!(desk.clear().answer(), gone());
    assert_eq!(desk.system.on_screen(), []);
    assert_eq!(
        desk.show(1, "no thread").answer(),
        failed(),
        "a post waits for one"
    );
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_panic_on_the_calls_own_thread_is_caught() {
    let desk = Desk::new();
    desk.shown(1);
    desk.engine.refuse_threads(true);
    desk.system.removals_go([Fault::Panics]);
    assert_eq!(desk.clear().answer(), failed());
    assert_eq!(desk.clear().answer(), gone());
}

#[test]
fn a_debt_with_no_pace_thread_waits_for_a_call() {
    let desk = Desk::new();
    desk.shown(1);
    desk.engine.advance(1_250);
    desk.engine.wait_for_pace_end();
    desk.engine.refuse_threads(true);
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    desk.engine.refuse_threads(false);
    desk.engine.advance(1_000);
    // Any call finds what is owed.
    desk.call(ABILITIES).answer().expect("the abilities");
    desk.idle();
    assert_eq!(desk.system.on_screen(), []);
}

#[test]
fn a_panic_in_the_hosts_end_stops_no_answer() {
    let desk = Desk::new();
    let panics = Arc::new(|_, _| panic!("the host panics"));
    let reply = HalfReply::new(1, true, Arc::default(), panics);
    let show = HalfCall::new(1, super::super::SHOW, true, show_request(1, "one"), reply);
    desk.engine.call(show);
    let second = desk.shown(2);
    desk.engine.advance(1_250);
    assert_eq!(second.answer(), done());
    desk.idle();
}

#[test]
fn with_no_thread_a_held_answer_goes_out() {
    let desk = Desk::new();
    // Before the pace thread is started, and after the surface's.
    let post = desk.system.hold_next_post();
    let show = desk.show(1, "shown");
    post.wait_until_it_runs();
    desk.engine.refuse_threads(true);
    post.let_go();
    assert_eq!(show.answer(), done());
    assert_eq!(desk.engine.counts(), (0, 0));
}
