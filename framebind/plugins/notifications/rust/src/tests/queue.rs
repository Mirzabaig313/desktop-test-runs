//! The order and the pace of the calls that change what is on screen.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::plugin::PluginError;

use crate::{
    Importance, MAX_SCHEDULE_AHEAD_MS, MAX_WAITING_SHOWS, Notification, NotificationChannel,
    NotificationError, clear, remove, schedule, show, wire,
};

use super::{Heard, Outcome, Phone, Sent, id};
use crate::platform::request::{read_remove, read_schedule, read_show};

const DROPPED: Outcome = Err(NotificationError::Dropped);

/// A call in short: its method, its id and its title.
fn brief(sent: &Sent) -> (u32, u32, String) {
    let (id, title) = match sent.method {
        wire::SHOW => {
            let post = read_show(&sent.payload).expect("a show");
            (post.id.number(), post.notification.title.to_owned())
        }
        wire::SCHEDULE => {
            let post = read_schedule(&sent.payload).expect("a schedule");
            (post.id.number(), post.notification.title.to_owned())
        }
        wire::REMOVE => {
            let id = read_remove(&sent.payload).expect("a remove");
            (id.number(), String::new())
        }
        _ => (0, String::new()),
    };
    (sent.method, id, title)
}

fn briefs(sent: &[Sent]) -> Vec<(u32, u32, String)> {
    sent.iter().map(brief).collect()
}

fn call(method: u32, id: u32, title: &str) -> (u32, u32, String) {
    (method, id, title.to_owned())
}

impl Phone {
    /// Shows `first` under 0 and returns its call, which stays without an answer.
    fn busy_with(&mut self, first: &'static str) -> u64 {
        self.show(0, Notification::fixed(first));
        let calls = self.calls();
        assert_eq!(briefs(&calls), [call(wire::SHOW, 0, first)]);
        calls[0].id
    }

    fn schedule(&mut self, number: u32, after_ms: u32, title: &'static str) -> Heard {
        let heard = Heard::default();
        let on_result = heard.listener();
        self.update(|| schedule(id(number), after_ms, Notification::fixed(title), on_result));
        heard
    }

    fn remove(&mut self, number: u32) -> Heard {
        let heard = Heard::default();
        let on_result = heard.listener();
        self.update(|| remove(id(number), on_result));
        heard
    }

    fn clear(&mut self) -> Heard {
        let heard = Heard::default();
        let on_result = heard.listener();
        self.update(|| clear(on_result));
        heard
    }
}

#[test]
fn a_show_sends_one_sensitive_message() {
    let mut phone = Phone::new();
    let heard = phone.show(4, Notification::fixed("Done"));
    let calls = phone.calls();
    assert_eq!(briefs(&calls), [call(wire::SHOW, 4, "Done")]);
    assert!(calls[0].sensitive);
    phone.deliver();
    assert_eq!(heard.take(), [], "nothing before the answer");
    phone.reply(calls[0].id, Ok(vec![0]));
    assert_eq!(heard.take(), [Ok(())]);
}

#[test]
fn each_outcome_reaches_the_app() {
    let off = Err(NotificationError::NotificationsOff);
    let bad = Err(NotificationError::Plugin(PluginError::BadMessage));
    for (byte, expected) in [(1, off), (2, Err(NotificationError::ChannelOff)), (3, bad)] {
        let mut phone = Phone::answering(move |_| Ok(vec![byte]));
        let heard = phone.show(0, Notification::fixed("Done"));
        phone.deliver();
        assert_eq!(heard.take(), [expected]);
    }
}

#[test]
fn a_second_show_waits_for_the_answer() {
    let mut phone = Phone::new();
    let first = phone.busy_with("one");
    phone.show(1, Notification::fixed("two"));
    phone.show(2, Notification::fixed("three"));
    phone.deliver();
    assert_eq!(phone.calls(), []);
    phone.reply(first, Ok(vec![0]));
    let calls = phone.calls();
    assert_eq!(briefs(&calls), [call(wire::SHOW, 1, "two")]);
    phone.reply(calls[0].id, Err(PluginError::BadMessage));
    let calls = phone.calls();
    assert_eq!(
        briefs(&calls),
        [call(wire::SHOW, 2, "three")],
        "a failure does not hold the queue"
    );
}

#[test]
fn a_waiting_show_of_its_id_is_replaced() {
    let mut phone = Phone::new();
    let first = phone.busy_with("one");
    let old = phone.show(1, Notification::fixed("old"));
    phone.show(2, Notification::fixed("other"));
    // The old one's callback waits for its result alone, so only the queue holds it back.
    phone.deliver();
    let new = phone.show(1, Notification::fixed("new"));
    assert_eq!(old.take(), [], "never from inside the call");
    phone.deliver();
    assert_eq!(old.take(), [DROPPED]);
    phone.reply(first, Ok(vec![0]));
    let calls = phone.calls();
    assert_eq!(
        briefs(&calls),
        [call(wire::SHOW, 1, "new")],
        "its turn is kept"
    );
    phone.reply(calls[0].id, Ok(vec![0]));
    assert_eq!(new.take(), [Ok(())]);
    assert_eq!(briefs(&phone.calls()), [call(wire::SHOW, 2, "other")]);
}

#[test]
fn a_ninth_waiting_show_is_busy() {
    let mut phone = Phone::new();
    let first = phone.busy_with("one");
    let waiting: Vec<Heard> = (1..=8)
        .map(|n| phone.show(n, Notification::fixed("waits")))
        .collect();
    assert_eq!(waiting.len(), MAX_WAITING_SHOWS);
    let ninth = phone.show(9, Notification::fixed("ninth"));
    let again = phone.show(8, Notification::fixed("again"));
    phone.deliver();
    assert_eq!(ninth.take(), [Err(NotificationError::Busy)]);
    assert_eq!(again.take(), [], "a waiting id takes no more room");
    phone.reply(first, Ok(vec![0]));
    let after = phone.show(9, Notification::fixed("after"));
    phone.deliver();
    assert_eq!(after.take(), [], "there is room again");
}

#[test]
fn a_callback_that_shows_again_is_heard() {
    let mut phone = Phone::new();
    let heard = Heard::default();
    let second = heard.listener();
    phone.update(|| {
        show(id(0), Notification::fixed("one"), move |_| {
            show(id(0), Notification::fixed("two"), second);
        });
    });
    let first = phone.calls()[0].id;
    phone.reply(first, Ok(vec![0]));
    let calls = phone.calls();
    assert_eq!(briefs(&calls), [call(wire::SHOW, 0, "two")]);
    phone.reply(calls[0].id, Ok(vec![0]));
    assert_eq!(heard.take(), [Ok(())]);
}

#[test]
fn a_callbacks_panic_leaves_the_queue_running() {
    let mut phone = Phone::new();
    phone.update(|| {
        show(id(0), Notification::fixed("one"), |_| {
            panic!("the app's own")
        })
    });
    let first = phone.calls()[0].id;
    phone.show(1, Notification::fixed("two"));
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        phone.reply(first, Ok(vec![0]));
    }));
    assert!(ran.is_err());
    assert_eq!(briefs(&phone.calls()), [call(wire::SHOW, 1, "two")]);
}

#[test]
fn a_schedule_sends_its_delay_at_once() {
    let mut phone = Phone::new();
    phone.busy_with("one");
    let heard = phone.schedule(5, MAX_SCHEDULE_AHEAD_MS, "later");
    let calls = phone.calls();
    assert_eq!(briefs(&calls), [call(wire::SCHEDULE, 5, "later")]);
    assert!(calls[0].sensitive);
    let post = read_schedule(&calls[0].payload).expect("a schedule");
    assert_eq!(post.after_ms, Some(2_592_000_000));
    phone.reply(calls[0].id, Ok(vec![0]));
    assert_eq!(heard.take(), [Ok(())]);
}

#[test]
fn a_delay_out_of_range_is_refused() {
    let mut phone = Phone::new();
    for after_ms in [0, MAX_SCHEDULE_AHEAD_MS + 1, u32::MAX] {
        let heard = phone.schedule(0, after_ms, "later");
        phone.deliver();
        assert_eq!(heard.take(), [Err(NotificationError::DelayOutOfRange)]);
    }
    assert_eq!(phone.calls(), []);
}

#[test]
fn a_scheduled_content_is_checked_like_a_show() {
    let mut phone = Phone::new();
    let heard = phone.schedule(0, 1, "a\u{202e}b");
    phone.deliver();
    assert!(matches!(
        heard.take()[..],
        [Err(NotificationError::Content(_))]
    ));
    assert_eq!(phone.calls(), []);
}

#[test]
fn a_system_without_schedules_says_so() {
    let mut phone = Phone::answering(|_| Ok(vec![3]));
    let heard = phone.schedule(0, 1, "later");
    phone.deliver();
    assert_eq!(heard.take(), [Err(NotificationError::NotOnThisSystem)]);
}

#[test]
fn a_schedule_goes_behind_its_waiting_show() {
    let mut phone = Phone::new();
    let first = phone.busy_with("one");
    phone.show(1, Notification::fixed("now"));
    let old = phone.schedule(1, 1, "old");
    phone.schedule(1, 2, "later");
    phone.deliver();
    assert_eq!(old.take(), [DROPPED]);
    assert_eq!(phone.calls(), [], "the show would take it away");
    phone.reply(first, Ok(vec![0]));
    assert_eq!(
        briefs(&phone.calls()),
        [call(wire::SHOW, 1, "now"), call(wire::SCHEDULE, 1, "later")]
    );
}

#[test]
fn a_newer_show_drops_the_schedule_behind_it() {
    let mut phone = Phone::new();
    let first = phone.busy_with("one");
    phone.show(1, Notification::fixed("old"));
    let later = phone.schedule(1, 1, "later");
    phone.show(1, Notification::fixed("new"));
    phone.deliver();
    assert_eq!(later.take(), [DROPPED]);
    phone.reply(first, Ok(vec![0]));
    assert_eq!(briefs(&phone.calls()), [call(wire::SHOW, 1, "new")]);
}

#[test]
fn a_remove_drops_what_waits_for_its_id() {
    let mut phone = Phone::new();
    let first = phone.busy_with("one");
    let shown = phone.show(1, Notification::fixed("two"));
    let later = phone.schedule(1, 1, "later");
    phone.show(2, Notification::fixed("three"));
    let removed = phone.remove(1);
    let calls = phone.calls();
    assert_eq!(briefs(&calls), [call(wire::REMOVE, 1, "")]);
    phone.reply(calls[0].id, Ok(vec![]));
    assert_eq!(removed.take(), [Ok(())]);
    assert_eq!((shown.take(), later.take()), (vec![DROPPED], vec![DROPPED]));
    phone.reply(first, Ok(vec![0]));
    assert_eq!(briefs(&phone.calls()), [call(wire::SHOW, 2, "three")]);
}

#[test]
fn a_remove_goes_out_with_nothing_shown() {
    let mut phone = Phone::new();
    phone.remove(23);
    assert_eq!(briefs(&phone.calls()), [call(wire::REMOVE, 23, "")]);
}

#[test]
fn a_clear_drops_every_waiting_show_first() {
    let mut phone = Phone::new();
    let first = phone.busy_with("one");
    let shows: Vec<Heard> = (1..=3)
        .map(|n| phone.show(n, Notification::fixed("waits")))
        .collect();
    let later = phone.schedule(2, 1, "later");
    let cleared = phone.clear();
    let calls = phone.calls();
    assert_eq!(briefs(&calls), [call(wire::CLEAR, 0, "")]);
    phone.reply(first, Ok(vec![0]));
    phone.reply(calls[0].id, Ok(vec![]));
    assert_eq!(cleared.take(), [Ok(())]);
    assert_eq!(phone.calls(), [], "no show goes out after the clear");
    for heard in shows.iter().chain([&later]) {
        assert_eq!(heard.take(), [DROPPED]);
    }
}

#[test]
fn a_clear_goes_out_in_a_new_run() {
    let mut phone = Phone::new();
    phone.clear();
    let calls = phone.calls();
    assert_eq!(briefs(&calls), [call(wire::CLEAR, 0, "")]);
    assert_eq!(calls[0].payload, []);
}

#[test]
fn a_failed_clear_is_told() {
    let mut phone = Phone::answering(|_| Err(PluginError::TimedOut));
    let heard = phone.clear();
    phone.deliver();
    let failed = NotificationError::Plugin(PluginError::TimedOut);
    assert_eq!(heard.take(), [Err(failed)]);
    assert_eq!(phone.calls().len(), 1, "the half makes it again");
}

#[test]
fn a_refused_clear_holds_a_later_show() {
    let mut phone = Phone::new();
    let shown = phone.busy_with("old");
    phone.reply(shown, Ok(vec![0]));
    let cleared = phone.clear();
    phone.show(0, Notification::fixed("after"));
    let calls = phone.calls();
    assert_eq!(briefs(&calls), [call(wire::CLEAR, 0, "")]);
    phone.reply(calls[0].id, Err(PluginError::Busy));
    assert_eq!(cleared.take(), [Err(NotificationError::Busy)]);
    assert_eq!(phone.calls(), [], "the show waits for the clear");
}

#[test]
fn a_ninth_channel_is_refused_by_a_schedule() {
    const IDS: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let mut phone = Phone::answering(|_| Ok(vec![0]));
    for (last, name) in IDS.iter().enumerate() {
        let channel = NotificationChannel::new(name, "N", Importance::Normal);
        let notification = Notification::fixed("later").channel(channel);
        let heard = Heard::default();
        let on_result = heard.listener();
        phone.update(|| schedule(id(0), 1, notification, on_result));
        phone.deliver();
        let expected = if last == 7 {
            Err(NotificationError::TooManyChannels)
        } else {
            Ok(())
        };
        assert_eq!(heard.take(), [expected], "{name}");
    }
    assert_eq!(phone.calls().len(), 7);
}

#[test]
fn a_callback_runs_once_at_most() {
    let count = Rc::new(Cell::new(0));
    let keep = Rc::clone(&count);
    let mut phone = Phone::new();
    phone.update(|| {
        show(id(0), Notification::fixed("one"), move |_| {
            keep.set(keep.get() + 1);
        });
    });
    let call = phone.calls()[0].id;
    phone.reply(call, Ok(vec![0]));
    phone.reply(call, Ok(vec![0]));
    phone.clear();
    phone.deliver();
    assert_eq!(count.get(), 1);
}
