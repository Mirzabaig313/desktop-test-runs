//! An end that a full queue refused is owed until the platform half takes it, with no call from the
//! app. The wait before it is sent again ends when a test says so.

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::registry::end_timer::EndTimer;
use crate::registry::registry;
use crate::wire::{END, END_ALL, SHOW};
use crate::{LiveUpdate, LiveUpdateError, MAX_BUSY_RETRIES, MAX_LIVE_UPDATES, end_all, start};

/// The sends of an end before it is owed: the first and each retry at once.
const SENDS: usize = 1 + MAX_BUSY_RETRIES as usize;

/// A phone that shows everything, and whose queue refuses every end while the flag is set.
fn full_phone() -> (Phone, Arc<EndTimer>, Arc<AtomicBool>) {
    let mut phone = Phone::new();
    let is_full = Arc::new(AtomicBool::new(true));
    let refuses = Arc::clone(&is_full);
    phone.answer_with(move |method| match method {
        SHOW => shown(1),
        _ if refuses.load(Ordering::SeqCst) => Err(PluginError::Busy),
        _ => Ok(Vec::new()),
    });
    let timer = phone.update(|| registry().timer());
    timer.use_fake();
    (phone, timer, is_full)
}

fn started(phone: &mut Phone, title: &str) -> LiveUpdate {
    let live = phone.update(|| start(titled_as(title))).expect("starts");
    phone.deliver();
    live
}

/// The wait is over, and what it woke is delivered.
fn wait_over(phone: &mut Phone, timer: &EndTimer) {
    timer.end_wait();
    phone.deliver();
}

#[test]
fn a_busy_end_is_sent_until_it_is_taken() {
    let (mut phone, timer, is_full) = full_phone();
    drop(started(&mut phone, "A"));
    phone.deliver();
    assert_eq!(phone.calls(END).len(), SENDS);
    for tries in 1..=8 {
        // Nothing goes out before the wait is over.
        phone.deliver();
        assert_eq!(phone.calls(END).len(), SENDS + tries - 1);
        wait_over(&mut phone, &timer);
        assert_eq!(phone.calls(END).len(), SENDS + tries);
    }
    let seconds = [1, 2, 4, 8, 16, 32, 60, 60, 60].map(|s| s * 1_000);
    assert_eq!(timer.waits(9), seconds);

    is_full.store(false, Ordering::SeqCst);
    wait_over(&mut phone, &timer);
    let ends = phone.calls(END);
    assert_eq!(ends.len(), SENDS + 9);
    assert!(ends.iter().all(|sent| sent.payload == ends[0].payload));
    assert!(!timer.has_thread(), "nothing is owed");

    // The next one begins with the shortest wait again.
    is_full.store(true, Ordering::SeqCst);
    drop(started(&mut phone, "B"));
    phone.deliver();
    assert_eq!(timer.waits(10).last(), Some(&1_000));
}

#[test]
fn a_busy_end_all_is_sent_until_it_is_taken() {
    let (mut phone, timer, is_full) = full_phone();
    let old = started(&mut phone, "A");
    phone.update(end_all);
    phone.deliver();
    let newer = started(&mut phone, "B");
    is_full.store(false, Ordering::SeqCst);
    wait_over(&mut phone, &timer);

    assert_eq!(
        phone.calls(END_ALL).len(),
        1,
        "a second one would end B too"
    );
    let old_id = show_of(&phone.calls(SHOW)[0]).0;
    let ends = phone.calls(END);
    assert!(ends.len() > MAX_BUSY_RETRIES as usize);
    assert!(ends.iter().all(|sent| sent.payload == old_id.to_le_bytes()));
    assert!(!timer.has_thread());
    drop((old, newer));
}

#[test]
fn a_busy_end_all_with_nothing_shown_is_kept() {
    let (mut phone, timer, is_full) = full_phone();
    // An app calls it at its start, for what an earlier run left.
    phone.update(end_all);
    phone.deliver();
    assert_eq!(phone.calls(END_ALL).len(), SENDS);
    is_full.store(false, Ordering::SeqCst);
    wait_over(&mut phone, &timer);
    assert_eq!(phone.calls(END_ALL).len(), SENDS + 1);
    assert!(!timer.has_thread());
}

#[test]
fn an_owed_end_all_never_ends_a_newer_one() {
    let (mut phone, timer, _is_full) = full_phone();
    phone.update(end_all);
    phone.deliver();
    let newer = started(&mut phone, "B");
    let sent = phone.calls(END_ALL).len();
    wait_over(&mut phone, &timer);
    assert_eq!(phone.calls(END_ALL).len(), sent);
    drop(newer);
}

#[test]
fn an_end_all_takes_over_the_owed_ends() {
    let (mut phone, timer, is_full) = full_phone();
    drop(started(&mut phone, "A"));
    phone.deliver();
    is_full.store(false, Ordering::SeqCst);
    phone.update(end_all);
    phone.deliver();
    assert_eq!(phone.calls(END).len(), SENDS);
    assert_eq!(phone.calls(END_ALL).len(), 1);
    wait_over(&mut phone, &timer);
    assert_eq!(phone.calls(END).len(), SENDS, "nothing is owed");
}

#[test]
fn an_owed_end_counts_as_a_live_update() {
    let (mut phone, timer, is_full) = full_phone();
    let handles: Vec<LiveUpdate> = (0..MAX_LIVE_UPDATES)
        .map(|_| started(&mut phone, "A"))
        .collect();
    drop(handles);
    phone.deliver();
    let refused = phone.update(|| start(titled_as("B")));
    assert!(matches!(refused, Err(LiveUpdateError::TooManyLiveUpdates)));
    is_full.store(false, Ordering::SeqCst);
    wait_over(&mut phone, &timer);
    assert!(phone.update(|| start(titled_as("B"))).is_ok());
}

#[test]
fn an_owed_end_goes_out_when_the_plugin_runs() {
    let (mut phone, _timer, is_full) = full_phone();
    drop(started(&mut phone, "A"));
    phone.deliver();
    is_full.store(false, Ordering::SeqCst);
    // The wait is not over.
    let live = started(&mut phone, "B");
    assert_eq!(phone.calls(END).len(), SENDS + 1);
    phone.deliver();
    assert_eq!(phone.calls(END).len(), SENDS + 1, "it was taken");
    drop(live);
}

#[test]
fn a_drop_into_a_full_inbox_ends_in_time() {
    let (mut phone, timer, is_full) = full_phone();
    is_full.store(false, Ordering::SeqCst);
    let live = started(&mut phone, "A");
    fill_the_inbox(&mut phone);
    drop(live);
    phone.deliver();
    assert!(phone.calls(END).is_empty(), "its drop was refused");
    wait_over(&mut phone, &timer);
    assert_eq!(phone.calls(END).len(), 1);
    assert!(!timer.has_thread());
}

#[test]
fn a_wake_into_a_full_inbox_is_sent_again() {
    let (mut phone, timer, is_full) = full_phone();
    drop(started(&mut phone, "A"));
    phone.deliver();
    is_full.store(false, Ordering::SeqCst);
    timer.waits(1);
    fill_the_inbox(&mut phone);
    timer.end_wait();
    assert_eq!(timer.waits(2), [1_000, 2_000]);
    phone.deliver();
    assert_eq!(phone.calls(END).len(), SENDS);
    wait_over(&mut phone, &timer);
    assert_eq!(phone.calls(END).len(), SENDS + 1);
}

#[test]
fn a_retry_refused_by_the_inbox_is_owed() {
    // Its calls are answered by hand.
    let mut phone = Phone::new();
    let timer = phone.update(|| registry().timer());
    timer.use_fake();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    drop(live);
    phone.deliver();
    let ends = phone.calls(END);
    assert_eq!(ends.len(), 1);
    fill_the_inbox(&mut phone);
    phone.reply(ends[0].id, Err(PluginError::Busy));
    assert_eq!(phone.calls(END).len(), 1, "nothing was queued");
    wait_over(&mut phone, &timer);
    assert_eq!(phone.calls(END).len(), 2);
}

#[test]
fn an_end_all_refused_twice_is_owed_by_id() {
    let mut phone = Phone::new();
    let timer = phone.update(|| registry().timer());
    timer.use_fake();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    let id = show_of(&phone.calls(SHOW)[0]).0;
    phone.update(end_all);
    let end_all = phone.calls(END_ALL)[0].id;
    // The host's queue is full, and the app's own.
    fill_the_inbox(&mut phone);
    phone.reply(end_all, Err(PluginError::Busy));
    assert!(phone.calls(END).is_empty());
    wait_over(&mut phone, &timer);
    let ends = phone.calls(END);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].payload, id.to_le_bytes());
    drop(live);
}

#[test]
fn owed_ends_ask_for_no_frame() {
    let (mut phone, timer, _is_full) = full_phone();
    let handles = [started(&mut phone, "A"), started(&mut phone, "B")];
    drop(handles);
    phone.deliver();
    assert_eq!(phone.calls(END).len(), 2 * SENDS);
    phone.app.assert_at_rest();
    phone.app.assert_steady();
    phone.file();
    assert_eq!(phone.calls(END).len(), 2 * SENDS, "no frame sends one");
    // Two ends are owed, and one thread waits.
    assert_eq!(timer.waits(1), [1_000]);
    wait_over(&mut phone, &timer);
    assert_eq!(phone.calls(END).len(), 2 * SENDS + 2);
    phone.app.assert_at_rest();
    assert_eq!(timer.waits(2), [1_000, 2_000]);
}

#[test]
fn the_end_thread_leaves_with_the_app() {
    let (mut phone, timer, _is_full) = full_phone();
    drop(started(&mut phone, "A"));
    phone.deliver();
    timer.waits(1);
    drop(phone);
    timer.wait_until_gone();
}

/// The real wait, which the other tests leave out.
#[test]
fn a_real_wait_wakes_the_plugin() {
    let mut phone = Phone::new();
    let is_full = Arc::new(AtomicBool::new(true));
    let refuses = Arc::clone(&is_full);
    phone.answer_with(move |_| match refuses.load(Ordering::SeqCst) {
        true => Err(PluginError::Busy),
        false => Ok(Vec::new()),
    });
    let timer = phone.update(|| registry().timer());
    timer.shorten_wait(1);
    phone.update(end_all);
    phone.deliver();
    timer.wait_until_gone();
    is_full.store(false, Ordering::SeqCst);
    phone.deliver();
    assert_eq!(phone.calls(END_ALL).len(), SENDS + 1);
}

#[test]
fn a_real_wait_ends_with_the_app() {
    let mut phone = Phone::new();
    phone.answer_with(|_| Err(PluginError::Busy));
    phone.update(end_all);
    phone.deliver();
    let timer = phone.update(|| registry().timer());
    assert!(timer.has_thread());
    drop(phone);
    timer.wait_until_gone();
}
