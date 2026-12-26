//! The checks of each message against the half's channel, and every bound with its refusal.

use super::*;
use crate::app_config::MAX_PLATFORM_HALVES;
use crate::plugin_native::{MAX_QUEUED, MAX_QUEUED_BYTES};

/// The half's channel name with a larger limit: what an app that declares its own copy sends.
const WIDE: Channel = Channel::plain("test.half").max_message(1024);
/// The half's channel name, sensitive.
const HALF_AS_SECRET: Channel = Channel::secret("test.half").max_message(64);
/// [`HALF_AS_SECRET`] with a larger limit than the half's.
const WIDE_AS_SECRET: Channel = Channel::secret("test.half").max_message(1024);
/// The sensitive channel's name, not sensitive.
const SECRET_AS_PLAIN: Channel = Channel::plain("test.secret").max_message(64);
/// A channel whose limit lets the queue's byte bound be reached.
const ROOMY: Channel = Channel::plain("test.roomy").max_message(32 << 20);

/// Sends an `ECHO` and checks it is the next call the half sees: the calls before it never
/// reached the half.
fn next_seen_is(host: &mut Host, fake: &Fake, channel: Channel, id: u64) {
    host.call(channel, ECHO, &[]);
    assert!(
        matches!(fake.next(), Seen::Call { id: seen, .. } if seen == id),
        "the half saw nothing before call {id}"
    );
}

#[test]
fn a_call_over_the_halfs_limit_is_too_large() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies = host.call(WIDE, ECHO, &[1; 65]);
    assert!(host.deliver_after_wake());
    assert_eq!(bytes(&replies), [Err(PluginError::TooLarge)]);
    next_seen_is(&mut host, &fake, HALF, 2);
}

#[test]
fn a_sensitive_flag_mismatch_is_a_bad_message() {
    let (secret, secret_fake) = fake(SECRET, 1);
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half).platform_half(secret), ShellPlugins::None);
    let marked = host.call(HALF_AS_SECRET, ECHO, b"x");
    let unmarked = host.call(SECRET_AS_PLAIN, ECHO, b"y");
    assert!(host.deliver_after_wake());
    assert_eq!(bytes(&marked), [Err(PluginError::BadMessage)]);
    assert_eq!(bytes(&unmarked), [Err(PluginError::BadMessage)]);
    next_seen_is(&mut host, &fake, HALF, 3);
    next_seen_is(&mut host, &secret_fake, SECRET, 4);
}

#[test]
fn a_mismatched_call_over_the_limit_is_a_bad_message() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies = host.call(WIDE_AS_SECRET, ECHO, &[1; 65]);
    assert!(host.deliver_after_wake());
    assert_eq!(bytes(&replies), [Err(PluginError::BadMessage)]);
    next_seen_is(&mut host, &fake, HALF, 2);
}

#[test]
fn a_reply_over_the_limit_is_too_large() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let replies = host.call(WIDE, BIG, &[]);
    fake.next();
    assert!(host.deliver_after_wake());
    assert_eq!(
        bytes(&replies),
        [Err(PluginError::TooLarge)],
        "over the half's 64 bytes, within the app's 1,024"
    );
}

#[test]
fn an_event_over_the_limit_is_dropped() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&heard);
    host.core.app_mut().update(|| {
        WIDE.listen(move |event, payload| sink.borrow_mut().push((event, payload.len())))
    });
    assert!(matches!(fake.next(), Seen::Listen { .. }));
    let events = fake.events();
    events.emit(1, vec![0; 65]);
    assert_eq!(host.wakes(), 0, "dropped before the bridge: no wake");
    events.emit(2, vec![0; 64]);
    assert!(host.deliver_after_wake());
    assert_eq!(*heard.borrow(), [(2, 64)]);
}

#[test]
fn a_full_queue_answers_busy() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(HALF, PARK, &[]);
    fake.next();
    let queued: Vec<Replies> = (0..MAX_QUEUED)
        .map(|_| host.call(HALF, ECHO, &[]))
        .collect();
    assert_eq!(host.halves().pool(HALF.name()).waiting(), MAX_QUEUED);
    assert_eq!(host.wakes(), 0);
    let refused = host.call(HALF, ECHO, &[]);
    assert!(host.deliver_after_wake());
    assert_eq!(bytes(&refused), [Err(PluginError::Busy)]);
    assert!(
        queued.iter().all(|r| r.borrow().is_empty()),
        "the queued ones wait"
    );
    fake.open();
}

#[test]
fn a_queue_over_its_bytes_answers_busy() {
    let (half, fake) = fake(ROOMY, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.call(ROOMY, PARK, &[]);
    fake.next();
    let first = host.call(ROOMY, ECHO, &vec![1; 10 << 20]);
    let over = host.call(ROOMY, ECHO, &vec![2; 7 << 20]);
    let fits = host.call(ROOMY, ECHO, &vec![3; (MAX_QUEUED_BYTES) - (10 << 20)]);
    let empty = host.call(ROOMY, ECHO, &[]);
    assert!(host.deliver_after_wake());
    assert_eq!(bytes(&over), [Err(PluginError::Busy)]);
    for waiting in [&first, &fits, &empty] {
        assert!(
            waiting.borrow().is_empty(),
            "queued: up to 16 MiB, and empty ones"
        );
    }
    assert_eq!(host.halves().pool(ROOMY.name()).waiting(), 3);
    fake.open();
}

#[test]
fn a_refused_thread_start_answers_busy() {
    let (half, _fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    host.halves().pool(HALF.name()).refuse_thread_starts();
    let replies = host.call(HALF, ECHO, b"x");
    assert!(host.deliver_after_wake());
    assert_eq!(bytes(&replies), [Err(PluginError::Busy)]);
    let pool = host.halves().pool(HALF.name());
    assert_eq!((pool.live(), pool.waiting()), (0, 0), "nothing stranded");
}

/// Checks that no log line names a channel.
fn no_channel_named(lines: &[String]) {
    assert!(lines.iter().all(|l| !l.contains("test.")), "{lines:?}");
}

#[test]
fn a_second_half_for_a_channel_is_refused() {
    let (first, first_fake) = fake(HALF, 1);
    let (second, second_fake) = fake(HALF, 1);
    let mut host = host(with_half(first).platform_half(second), ShellPlugins::None);
    let log = host.log();
    assert_eq!(log, ["plugin_half_refused=duplicate", "plugin_halves=1"]);
    no_channel_named(&log);
    assert_eq!(
        second_fake.next(),
        Seen::Dropped,
        "the refused one is let go"
    );
    next_seen_is(&mut host, &first_fake, HALF, 1);
}

#[test]
fn halves_past_the_bound_are_refused() {
    let mut config = bare();
    let mut fakes = Vec::new();
    for n in 0..=MAX_PLATFORM_HALVES {
        let name: &'static str = Box::leak(format!("test.half{n}").into_boxed_str());
        let (half, fake) = fake(Channel::plain(name), 1);
        config = config.platform_half(half);
        fakes.push(fake);
    }
    let host = host(config, ShellPlugins::None);
    let log = host.log();
    assert_eq!(log, ["plugin_half_refused=too_many", "plugin_halves=32"]);
    no_channel_named(&log);
    assert_eq!(fakes[MAX_PLATFORM_HALVES].next(), Seen::Dropped);
}

#[test]
fn a_concurrency_out_of_range_is_refused() {
    let (none, _) = fake(Channel::plain("test.zero"), 0);
    let (many, _) = fake(Channel::plain("test.nine"), MAX_HALF_THREADS + 1);
    let (most, most_fake) = fake(HALF, MAX_HALF_THREADS);
    let config = bare()
        .platform_half(none)
        .platform_half(many)
        .platform_half(most);
    let mut host = host(config, ShellPlugins::None);
    let log = host.log();
    assert_eq!(
        log,
        [
            "plugin_half_refused=concurrency",
            "plugin_half_refused=concurrency",
            "plugin_halves=1"
        ]
    );
    no_channel_named(&log);
    next_seen_is(&mut host, &most_fake, HALF, 1);
    let replies = host.call(Channel::plain("test.zero"), ECHO, &[]);
    assert!(host.deliver_after_wake());
    assert_eq!(
        bytes(&replies),
        [Err(PluginError::Missing)],
        "as a channel with no half"
    );
}

#[test]
fn cancels_past_the_bound_are_dropped_and_counted() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(with_half(half), ShellPlugins::None);
    fake.state.park_in_cancel.store(true, Ordering::SeqCst);
    let handles: Vec<CallHandle> = (0..MAX_QUEUED + 2)
        .map(|_| {
            // Each call is seen before the next is made: made at once, the last could find
            // the queue's own bound and be refused as busy.
            let handle = host.call_handle(HALF, KEEP, &[]).0;
            fake.calls(1);
            handle
        })
        .collect();
    let mut handles = handles.into_iter();
    host.cancel(handles.next().expect("made above"));
    assert!(
        matches!(fake.next(), Seen::Cancel { id: 1, .. }),
        "the thread holds it"
    );
    for handle in handles {
        host.cancel(handle);
    }
    assert_eq!(host.halves().control().dropped_cancels(), 1);
    fake.open();
}

/// A half whose `channel()` panics.
struct NoChannel;

impl PlatformHalf for NoChannel {
    fn channel(&self) -> Channel {
        std::panic::panic_any("a half's channel panics")
    }

    fn call(&self, call: HalfCall) {
        drop(call);
    }
}

#[test]
fn a_half_that_panics_at_start_is_refused() {
    let (half, fake) = fake(HALF, 1);
    let mut host = host(
        bare().platform_half(NoChannel).platform_half(half),
        ShellPlugins::None,
    );
    let log = host.log();
    assert_eq!(log, ["plugin_half_refused=panicked", "plugin_halves=1"]);
    next_seen_is(&mut host, &fake, HALF, 1);
}
