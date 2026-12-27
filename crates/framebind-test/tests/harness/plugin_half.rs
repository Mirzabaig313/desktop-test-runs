//! The driver of a platform half: the threads and the order a host gives, the answers, the
//! cancels, the events and the close, on a scripted half.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{
    Channel, HALF_FAILED_CODE, HalfCall, HalfEvents, HalfReply, PlatformHalf, PluginError,
};
use framebind_test::plugin::half::{HalfDriver, SentEvent};

use crate::support::panic_message;

const LIMIT: usize = 8;
const PLAIN: Channel = Channel::plain("app.half_driver").max_message(LIMIT);

/// How long a test waits before it fails instead of hanging.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// The methods of `Scripted`.
const ECHO: u32 = 1;
const KEEP: u32 = 2;
const PARK: u32 = 3;
const PANIC: u32 = 4;
const LONG_REPLY: u32 = 5;

/// A half that notes each entry with its thread's name, and does what the method says.
struct Scripted {
    concurrency: usize,
    entries: Mutex<Sender<(String, String)>>,
    kept: Mutex<Vec<HalfReply>>,
    events: Mutex<Vec<HalfEvents>>,
    /// A `PARK` call waits for one message.
    go: Mutex<Receiver<()>>,
    unlisten_panics: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Scripted {
    fn note(&self, entry: &str) {
        let name = thread::current().name().unwrap_or("unnamed").to_owned();
        let _ = lock(&self.entries).send((entry.to_owned(), name));
    }

    /// Sends one event through the sender of listen number `at`.
    fn emit(&self, at: usize, event: u32, payload: &[u8]) {
        let events = lock(&self.events)[at].clone();
        events.emit(event, payload.to_vec());
    }
}

impl PlatformHalf for Scripted {
    fn channel(&self) -> Channel {
        PLAIN
    }

    fn concurrency(&self) -> usize {
        self.concurrency
    }

    fn call(&self, call: HalfCall) {
        self.note(&format!("call {}", call.method()));
        match call.method() {
            ECHO => {
                let echo = call.payload().to_vec();
                call.reply(Ok(echo));
            }
            KEEP => lock(&self.kept).push(call.into_reply()),
            PARK => {
                let _ = lock(&self.go).recv_timeout(HANG_GUARD);
                call.reply(Ok(vec![PARK as u8]));
            }
            PANIC => panic!("a scripted fault"),
            LONG_REPLY => call.reply(Ok(vec![0; LIMIT + 1])),
            _ => call.reply(Err(PluginError::UnknownMethod)),
        }
    }

    fn cancel(&self, id: u64) {
        self.note(&format!("cancel {id}"));
    }

    fn listen(&self, events: HalfEvents) {
        lock(&self.events).push(events);
        self.note("listen");
    }

    fn unlisten(&self) {
        self.note("unlisten");
        assert!(
            !self.unlisten_panics.load(Ordering::SeqCst),
            "a scripted fault"
        );
    }

    fn unrun(&self, call: HalfCall) {
        self.note(&format!("unrun {}", call.id()));
        call.reply(Ok(Vec::new()));
    }

    fn close(&self) {
        self.note("close");
    }
}

/// A scripted half under a driver, what it noted, and the sender that lets a `PARK` call go.
struct Rig {
    half: Arc<Scripted>,
    driver: HalfDriver,
    entries: Receiver<(String, String)>,
    go: Sender<()>,
}

fn rig(concurrency: usize) -> Rig {
    let (entry_to, entries) = mpsc::channel();
    let (go, go_from) = mpsc::channel();
    let half = Arc::new(Scripted {
        concurrency,
        entries: Mutex::new(entry_to),
        kept: Mutex::default(),
        events: Mutex::default(),
        go: Mutex::new(go_from),
        unlisten_panics: AtomicBool::new(false),
    });
    let driver = HalfDriver::new(Arc::clone(&half) as Arc<dyn PlatformHalf>);
    Rig {
        half,
        driver,
        entries,
        go,
    }
}

impl Rig {
    /// The half's next entry, waited for.
    fn entry(&self) -> String {
        self.entries
            .recv_timeout(HANG_GUARD)
            .expect("the half is entered")
            .0
    }

    /// Every entry so far.
    fn entries(&self) -> Vec<String> {
        self.entries.try_iter().map(|(entry, _)| entry).collect()
    }
}

#[test]
fn an_answer_arrives_through_the_driver() {
    let rig = rig(1);
    let ticket = rig.driver.call(ECHO, vec![7, 8]);
    assert_eq!(ticket.answer(), Ok(vec![7, 8]));
    let unknown = rig.driver.call(99, Vec::new());
    assert_ne!(ticket.id(), unknown.id());
    assert_eq!(unknown.answer(), Err(PluginError::UnknownMethod));
}

#[test]
fn a_reply_kept_past_the_call_arrives() {
    let rig = rig(1);
    let ticket = rig.driver.call(KEEP, Vec::new());
    rig.driver.wait_for_calls();
    assert_eq!(ticket.try_answer(), None, "the half answers later");
    let reply = lock(&rig.half.kept).pop().expect("the half kept the reply");
    reply.send(Ok(vec![1]));
    assert_eq!(ticket.answer(), Ok(vec![1]));
}

#[test]
fn a_cancel_before_the_answer_drops_it() {
    let rig = rig(1);
    let ticket = rig.driver.call(KEEP, Vec::new());
    rig.driver.wait_for_calls();
    rig.driver.cancel(&ticket);
    rig.driver.wait_for_hooks();
    let reply = lock(&rig.half.kept).pop().expect("the half kept the reply");
    assert!(reply.is_cancelled());
    reply.send(Ok(vec![1]));
    assert_eq!(ticket.try_answer(), None);
    assert_eq!(
        rig.entries(),
        ["call 2".to_owned(), format!("cancel {}", ticket.id())]
    );
}

#[test]
fn a_queued_cancel_never_reaches_the_half() {
    let rig = rig(1);
    let parked = rig.driver.call(PARK, Vec::new());
    assert_eq!(rig.entry(), "call 3");
    let queued = rig.driver.call(ECHO, vec![1]);
    rig.driver.cancel(&queued);
    rig.go.send(()).expect("the parked call waits");
    assert_eq!(parked.answer(), Ok(vec![3]));
    rig.driver.wait_for_calls();
    rig.driver.wait_for_hooks();
    assert_eq!(queued.try_answer(), None);
    assert_eq!(rig.entries(), Vec::<String>::new());
}

#[test]
fn a_cancel_after_the_answer_does_nothing() {
    let rig = rig(1);
    let ticket = rig.driver.call(ECHO, vec![1]);
    rig.driver.wait_for_calls();
    rig.driver.cancel(&ticket);
    rig.driver.wait_for_hooks();
    assert_eq!(rig.entries(), ["call 1"]);
    assert_eq!(ticket.answer(), Ok(vec![1]));
}

#[test]
fn calls_and_hooks_run_on_their_threads() {
    let rig = rig(1);
    let kept = rig.driver.call(KEEP, Vec::new());
    rig.driver.wait_for_calls();
    rig.driver.cancel(&kept);
    let _log = rig.driver.listen();
    rig.driver.unlisten();
    rig.driver.close();
    rig.driver.wait_for_hooks();
    let entries: Vec<(String, String)> = rig.entries.try_iter().collect();
    let control = "framebind-plugin-control";
    let expected = [
        ("call 2".to_owned(), "framebind-plugin"),
        (format!("cancel {}", kept.id()), control),
        ("listen".to_owned(), control),
        ("unlisten".to_owned(), control),
        ("close".to_owned(), control),
    ];
    let expected: Vec<(String, String)> = expected
        .into_iter()
        .map(|(entry, thread)| (entry, thread.to_owned()))
        .collect();
    assert_eq!(entries, expected);
}

#[test]
fn the_concurrency_bounds_the_running_calls() {
    let rig = rig(2);
    // Each thread holds the half from the driver's start: two for calls and the control thread.
    assert_eq!(Arc::strong_count(&rig.half), 1 + 2 + 1);
    // Only one `PARK` call can hold the receiver; the other waits for it inside its call.
    let calls: Vec<_> = (0..3).map(|_| rig.driver.call(PARK, Vec::new())).collect();
    assert_eq!(
        (rig.entry(), rig.entry()),
        ("call 3".into(), "call 3".into())
    );
    assert_eq!(rig.entries(), Vec::<String>::new(), "the third call waits");
    for _ in 0..3 {
        rig.go.send(()).expect("the calls wait");
    }
    for call in &calls {
        assert_eq!(call.answer(), Ok(vec![3]));
    }
}

#[test]
fn a_message_over_the_limit_is_refused() {
    let rig = rig(1);
    let over = rig.driver.call(ECHO, vec![0; LIMIT + 1]);
    assert_eq!(over.answer(), Err(PluginError::TooLarge));
    assert_eq!(
        rig.entries(),
        Vec::<String>::new(),
        "the half never sees it"
    );
    let at = rig.driver.call(ECHO, vec![0; LIMIT]);
    assert_eq!(at.answer(), Ok(vec![0; LIMIT]));
    let reply = rig.driver.call(LONG_REPLY, Vec::new());
    assert_eq!(reply.answer(), Err(PluginError::TooLarge));
}

#[test]
fn a_panicking_call_answers_the_failed_code() {
    let rig = rig(1);
    let failed = rig.driver.call(PANIC, Vec::new());
    let expected = PluginError::Plugin {
        code: HALF_FAILED_CODE,
        message: "panicked".to_owned(),
    };
    assert_eq!(failed.answer(), Err(expected));
    assert_eq!(rig.driver.call(ECHO, vec![1]).answer(), Ok(vec![1]));
}

#[test]
fn events_arrive_while_the_driver_listens() {
    let rig = rig(1);
    let first = rig.driver.listen();
    rig.driver.wait_for_hooks();
    rig.half.emit(0, 5, &[1, 2]);
    rig.half.emit(0, 6, &[0; LIMIT + 1]);
    rig.half.emit(0, 7, &[3]);
    assert_eq!(first.wait_next(), SentEvent::new(5, vec![1, 2]));
    let rest: Vec<u32> = first.take().iter().map(|sent| sent.event).collect();
    assert_eq!(rest, [7], "the event over the limit is dropped");
    rig.driver.unlisten();
    rig.half.emit(0, 8, &[4]);
    assert_eq!(first.take(), Vec::new(), "nobody listens");
    // A host sends an event of any sender while the app listens, an earlier listen's too.
    let second = rig.driver.listen();
    rig.half.emit(0, 9, &[5]);
    assert_eq!(second.wait_next().event, 9);
    assert_eq!(first.take(), Vec::new());
}

/// A net for a race that no seam forces: many rounds, the reply sent on another thread.
#[test]
fn no_answer_arrives_after_its_cancel_returned() {
    let rig = rig(1);
    for round in 0..5_000 {
        let sends = AtomicBool::new(false);
        let ticket = rig.driver.call(KEEP, Vec::new());
        rig.driver.wait_for_calls();
        let reply = lock(&rig.half.kept).pop().expect("the half kept the reply");
        thread::scope(|scope| {
            let sends = &sends;
            scope.spawn(move || {
                sends.store(true, Ordering::SeqCst);
                reply.send(Ok(vec![1]));
            });
            while !sends.load(Ordering::SeqCst) {
                std::hint::spin_loop();
            }
            // Each round cancels at another point of the send.
            for _ in 0..round % 128 {
                std::hint::spin_loop();
            }
            rig.driver.cancel(&ticket);
            let _before = ticket.try_answer();
        });
        assert_eq!(ticket.try_answer(), None, "round {round}");
    }
}

/// A net for a race that no seam forces: many rounds, while another thread sends without a pause.
#[test]
fn no_event_arrives_after_its_unlisten_returned() {
    let rig = rig(1);
    let _first = rig.driver.listen();
    rig.driver.wait_for_hooks();
    rig.driver.unlisten();
    let done = AtomicBool::new(false);
    let late = thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                rig.half.emit(0, 5, &[1]);
            }
        });
        let late = (0..5_000).find(|_| {
            let log = rig.driver.listen();
            thread::yield_now();
            rig.driver.unlisten();
            let _before = log.take();
            (0..20).any(|_| {
                thread::yield_now();
                !log.take().is_empty()
            })
        });
        done.store(true, Ordering::SeqCst);
        late
    });
    assert_eq!(late, None, "the round of a late event");
}

#[test]
fn an_events_debug_holds_no_payload() {
    let sent = SentEvent::new(5, vec![201, 202]);
    assert_eq!(
        format!("{sent:?}"),
        "SentEvent { event: 5, payload_len: 2 }"
    );
}

#[test]
fn close_ends_every_pending_call() {
    let rig = rig(1);
    let _log = rig.driver.listen();
    rig.driver.wait_for_hooks();
    let kept = rig.driver.call(KEEP, Vec::new());
    let parked = rig.driver.call(PARK, Vec::new());
    assert_eq!(
        [rig.entry(), rig.entry(), rig.entry()],
        ["listen", "call 2", "call 3"]
    );
    let queued = rig.driver.call(ECHO, Vec::new());
    rig.driver.close();
    rig.driver.close();
    for call in [&kept, &parked, &queued] {
        assert_eq!(call.answer(), Err(PluginError::HostGone));
    }
    rig.driver.wait_for_hooks();
    assert_eq!(queued.try_answer(), None, "no second answer");
    assert_eq!(
        rig.entries(),
        [
            format!("cancel {}", kept.id()),
            format!("cancel {}", parked.id()),
            format!("unrun {}", queued.id()),
            "close".to_owned()
        ],
        "one close, after the running calls' cancels and the call that never ran"
    );
    rig.go.send(()).expect("the parked call waits");
    rig.driver.wait_for_calls();
    let late = rig.driver.call(ECHO, Vec::new());
    assert_eq!(late.answer(), Err(PluginError::HostGone));
    assert_eq!(rig.driver.listen().take(), Vec::new());
    rig.driver.unlisten();
    rig.driver.wait_for_hooks();
    assert_eq!(rig.entries(), Vec::<String>::new(), "nothing after close");
}

#[test]
fn a_dropped_driver_closes_its_half() {
    let Rig {
        driver, entries, ..
    } = rig(1);
    drop(driver);
    let (entry, _) = entries.recv_timeout(HANG_GUARD).expect("the half closes");
    assert_eq!(entry, "close");
    // The driver's threads end and let go of the half, whose sender ends the entries.
    let ended = entries.recv_timeout(HANG_GUARD);
    assert_eq!(ended, Err(mpsc::RecvTimeoutError::Disconnected));
}

#[test]
fn a_panicking_hook_fails_the_wait() {
    let rig = rig(1);
    rig.half.unlisten_panics.store(true, Ordering::SeqCst);
    let _log = rig.driver.listen();
    rig.driver.unlisten();
    let message = panic_message(|| rig.driver.wait_for_hooks());
    assert_eq!(message, "the half's `unlisten` panicked");
    // The thread goes on to the next hook, as a host's does.
    let _log = rig.driver.listen();
    rig.driver.wait_for_hooks();
}

#[test]
fn a_cancelled_call_has_no_answer() {
    let rig = rig(1);
    let ticket = rig.driver.call(KEEP, Vec::new());
    rig.driver.cancel(&ticket);
    let message = panic_message(|| drop(ticket.answer()));
    assert_eq!(
        message,
        "the call was cancelled, or its answer was taken: it has no answer"
    );
}

#[test]
fn a_second_listen_is_a_test_error() {
    let rig = rig(1);
    let _log = rig.driver.listen();
    let message = panic_message(|| drop(rig.driver.listen()));
    assert_eq!(message, "the driver listens already: a host listens once");
}
