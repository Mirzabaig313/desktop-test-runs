//! A `clear` that a full queue refused is owed until the platform half takes it, and holds back
//! what the app posts after it. The wait before it is sent again ends when a test says so.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use framebind_core::plugin::PluginError;
use framebind_core::{MAX_INBOX_VALUES, UI_CHANNEL_CAPACITY, ui_channel};

use crate::queue::clear_timer::ClearTimer;
use crate::queue::queue;
use crate::wire::{CLEAR, SCHEDULE, SHOW};
use crate::{MAX_WAITING_SHOWS, Notification, NotificationError, clear, schedule};

use super::{Heard, Phone, id, screen};
use crate::platform::request::{read_schedule, read_show};

const BUSY: NotificationError = NotificationError::Busy;

/// A phone whose queue refuses every call while the flag is set, and which schedules nothing.
struct Full {
    phone: Phone,
    timer: Arc<ClearTimer>,
    is_full: Arc<AtomicBool>,
}

impl Full {
    fn new() -> Full {
        let is_full = Arc::new(AtomicBool::new(false));
        let refuses = Arc::clone(&is_full);
        let mut phone = Phone::answering(move |method| {
            if refuses.load(Ordering::SeqCst) {
                return Err(PluginError::Busy);
            }
            Ok(match method {
                SHOW => vec![0],
                SCHEDULE => vec![3],
                _ => Vec::new(),
            })
        });
        let timer = phone.update(|| queue().timer());
        timer.use_fake();
        Full {
            phone,
            timer,
            is_full,
        }
    }

    fn set_full(&self, is_full: bool) {
        self.is_full.store(is_full, Ordering::SeqCst);
    }

    fn clear(&mut self) -> Heard {
        let heard = Heard::default();
        let on_result = heard.listener();
        self.phone.update(|| clear(on_result));
        heard
    }

    fn show(&mut self, number: u32, title: &'static str) -> Heard {
        self.phone.show(number, Notification::fixed(title))
    }

    fn schedule(&mut self, number: u32, title: &'static str) -> Heard {
        let heard = Heard::default();
        let on_result = heard.listener();
        self.phone
            .update(|| schedule(id(number), 1, Notification::fixed(title), on_result));
        heard
    }

    /// What reached the platform half or was refused since the last take: the method and the id.
    fn sent(&mut self) -> Vec<(u32, u32)> {
        self.phone.deliver();
        let calls = self.phone.calls();
        let number = |payload: &[u8], method| match method {
            SHOW => read_show(payload).expect("a show").id.number(),
            SCHEDULE => read_schedule(payload).expect("a schedule").id.number(),
            _ => 0,
        };
        calls
            .iter()
            .map(|sent| (sent.method, number(&sent.payload, sent.method)))
            .collect()
    }

    /// The wait is over; what it woke went out.
    fn sent_after_the_wait(&mut self) -> Vec<(u32, u32)> {
        self.timer.end_wait();
        self.sent()
    }
}

#[test]
fn a_refused_clear_goes_before_a_later_show() {
    let mut full = Full::new();
    full.show(5, "old");
    assert_eq!(full.sent(), [(SHOW, 5)]);
    full.set_full(true);
    let cleared = full.clear();
    let shown = full.show(0, "after");
    assert_eq!(full.sent(), [(CLEAR, 0)], "the show is held back");
    assert_eq!(cleared.take(), [Err(BUSY)]);
    assert_eq!(full.sent_after_the_wait(), [(CLEAR, 0)]);
    full.set_full(false);
    assert_eq!(full.sent_after_the_wait(), [(CLEAR, 0), (SHOW, 0)]);
    assert_eq!(shown.take(), [Ok(())]);
    assert_eq!(cleared.take(), [], "told once");
}

#[test]
fn a_refused_clear_goes_before_later_schedules() {
    let mut full = Full::new();
    full.set_full(true);
    full.clear();
    assert_eq!(full.sent(), [(CLEAR, 0)]);
    let schedules: Vec<Heard> = (0..24).map(|n| full.schedule(n, "later")).collect();
    let newer = full.schedule(3, "newer");
    assert_eq!(full.sent(), [], "each waits, one for an id");
    assert_eq!(schedules[3].take(), [Err(NotificationError::Dropped)]);
    full.set_full(false);
    let sent = full.sent_after_the_wait();
    assert_eq!(sent[0], (CLEAR, 0));
    assert_eq!(sent.len(), 1 + 24);
    let answer = [Err(NotificationError::NotOnThisSystem)];
    assert_eq!(newer.take(), answer);
    assert_eq!(schedules[4].take(), answer);
}

#[test]
fn a_schedule_answered_early_keeps_the_clear() {
    let mut full = Full::new();
    full.schedule(1, "before");
    assert_eq!(full.sent(), [(SCHEDULE, 1)]);
    full.set_full(true);
    full.clear();
    full.schedule(2, "after");
    full.show(3, "after");
    assert_eq!(full.sent(), [(CLEAR, 0)]);
    full.set_full(false);
    let sent = full.sent_after_the_wait();
    assert_eq!(sent, [(CLEAR, 0), (SCHEDULE, 2), (SHOW, 3)]);
}

#[test]
fn a_clear_is_sent_until_it_is_taken() {
    let mut full = Full::new();
    full.set_full(true);
    let cleared = full.clear();
    assert_eq!(full.sent(), [(CLEAR, 0)]);
    for _ in 0..8 {
        assert_eq!(full.sent(), [], "nothing before the wait is over");
        assert_eq!(full.sent_after_the_wait(), [(CLEAR, 0)]);
    }
    let seconds = [1, 2, 4, 8, 16, 32, 60, 60, 60].map(|s| s * 1_000);
    assert_eq!(full.timer.waits(9), seconds);
    full.set_full(false);
    assert_eq!(full.sent_after_the_wait(), [(CLEAR, 0)]);
    assert!(!full.timer.has_thread(), "nothing is owed");
    assert_eq!(cleared.take(), [Err(BUSY)], "told once");
    full.set_full(true);
    full.clear();
    full.sent();
    assert_eq!(full.timer.waits(10).last(), Some(&1_000));
}

#[test]
fn a_refused_clear_outlives_its_screen() {
    let mut full = Full::new();
    full.set_full(true);
    let screen = screen(&mut full.phone);
    full.phone.update(|| screen.run(|| clear(|_| {})));
    full.phone.update(|| screen.dispose());
    assert_eq!(full.sent(), [(CLEAR, 0)]);
    assert_eq!(full.sent_after_the_wait(), [(CLEAR, 0)]);
    full.set_full(false);
    assert_eq!(full.sent_after_the_wait(), [(CLEAR, 0)]);
    assert!(!full.timer.has_thread());
}

#[test]
fn a_newer_clear_ends_the_wait() {
    let mut full = Full::new();
    full.set_full(true);
    full.clear();
    assert_eq!(full.sent(), [(CLEAR, 0)]);
    assert_eq!(full.timer.waits(1), [1_000]);
    let dropped = full.show(1, "between");
    full.set_full(false);
    let newer = full.clear();
    let shown = full.show(2, "after");
    assert_eq!(full.sent(), [(CLEAR, 0), (SHOW, 2)]);
    assert_eq!(newer.take(), [Ok(())]);
    assert_eq!(dropped.take(), [Err(NotificationError::Dropped)]);
    assert_eq!(shown.take(), [Ok(())]);
    full.timer.wait_until_gone();
    assert_eq!(full.sent(), [], "the wait ended with no clear");
}

#[test]
fn a_failed_clear_holds_nothing_back() {
    let mut phone = Phone::new();
    phone.update(|| clear(|_| {}));
    phone.show(1, Notification::fixed("after"));
    let clear = phone.calls();
    assert_eq!(clear.len(), 1);
    phone.reply(clear[0].id, Err(PluginError::TimedOut));
    let next: Vec<u32> = phone.calls().iter().map(|sent| sent.method).collect();
    assert_eq!(next, [SHOW], "the half got the clear, and makes it again");
}

#[test]
fn a_taken_clear_starts_no_thread() {
    let mut full = Full::new();
    let cleared = full.clear();
    assert_eq!(full.sent(), [(CLEAR, 0)]);
    assert_eq!(cleared.take(), [Ok(())]);
    assert!(!full.timer.has_thread());
}

#[test]
fn the_shows_behind_a_clear_are_bounded() {
    let mut full = Full::new();
    full.set_full(true);
    full.clear();
    full.sent();
    let waiting: Vec<Heard> = (0..8).map(|n| full.show(n, "waits")).collect();
    assert_eq!(waiting.len(), MAX_WAITING_SHOWS);
    let ninth = full.show(8, "ninth");
    assert_eq!(full.sent(), []);
    assert_eq!(ninth.take(), [Err(BUSY)]);
    assert!(waiting.iter().all(|heard| heard.take().is_empty()));
}

#[test]
fn the_apps_end_stops_the_wait() {
    let mut full = Full::new();
    full.set_full(true);
    full.clear();
    full.sent();
    full.timer.waits(1);
    drop(full.phone);
    full.timer.wait_until_gone();
}

#[test]
fn a_wake_that_finds_no_room_is_repeated() {
    let mut full = Full::new();
    full.set_full(true);
    full.clear();
    full.sent();
    let receivers = MAX_INBOX_VALUES / UI_CHANNEL_CAPACITY;
    for _ in 0..receivers {
        let sender = full.phone.update(|| ui_channel(|_: u8| {}));
        for _ in 0..UI_CHANNEL_CAPACITY {
            sender.send(0).expect("room left");
        }
    }
    full.timer.end_wait_only();
    assert_eq!(full.timer.waits(2), [1_000, 2_000]);
    assert_eq!(full.sent(), []);
    full.set_full(false);
    assert_eq!(full.sent_after_the_wait(), [(CLEAR, 0)]);
}

#[test]
fn a_real_wait_wakes_the_queue() {
    let mut phone = Phone::new();
    let timer = phone.update(|| queue().timer());
    timer.shorten_waits(1);
    phone.update(|| clear(|_| {}));
    let first = phone.calls()[0].id;
    phone.reply(first, Err(PluginError::Busy));
    timer.wait_until_gone();
    phone.deliver();
    let again = phone.calls();
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].method, CLEAR);
}
