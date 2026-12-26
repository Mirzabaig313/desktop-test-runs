//! The values a host hands a platform half: the call, its reply handle and the events.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use super::*;

/// What the host's end of a reply saw.
type Answers = Arc<Mutex<Vec<(u64, Result<Vec<u8>, PluginError>)>>>;

fn answers() -> (Answers, HalfAnswer) {
    let seen: Answers = Arc::default();
    let sink = Arc::clone(&seen);
    let answer: HalfAnswer = Arc::new(move |id, result| {
        sink.lock().expect("answers lock").push((id, result));
    });
    (seen, answer)
}

fn taken(seen: &Answers) -> Vec<(u64, Result<Vec<u8>, PluginError>)> {
    std::mem::take(&mut *seen.lock().expect("answers lock"))
}

/// Call 7 of method 3 with `payload`, and the flag its reply reads for a cancel.
fn half_call(sensitive: bool, payload: &[u8], answer: HalfAnswer) -> (HalfCall, Arc<AtomicBool>) {
    let cancelled = Arc::new(AtomicBool::new(false));
    let reply = HalfReply::new(7, sensitive, Arc::clone(&cancelled), answer);
    (
        HalfCall::new(7, 3, sensitive, payload.to_vec(), reply),
        cancelled,
    )
}

fn failed(message: &str) -> Result<Vec<u8>, PluginError> {
    Err(PluginError::Plugin {
        code: HALF_FAILED_CODE,
        message: message.to_owned(),
    })
}

#[test]
fn a_sensitive_half_call_is_wiped_on_drop() {
    let (_seen, answer) = answers();
    let (call, _) = half_call(true, b"secret", Arc::clone(&answer));
    assert_eq!(call.payload(), b"secret");
    assert_eq!(wiped_by(|| drop(call)), 6);
    let (plain, _) = half_call(false, b"plain", answer);
    assert_eq!(wiped_by(|| drop(plain)), 0, "a plain call is not wiped");
}

#[test]
fn take_payload_hands_the_wiping_over() {
    let (_seen, answer) = answers();
    let (mut call, _) = half_call(true, b"secret", answer);
    let bytes: Zeroizing<Vec<u8>> = call.take_payload();
    assert_eq!(*bytes, b"secret");
    assert!(call.payload().is_empty());
    assert_eq!(wiped_by(|| drop(call)), 0, "the wrapper owns the bytes now");
}

#[test]
fn into_reply_wipes_the_payload_at_once() {
    let (seen, answer) = answers();
    let (call, _) = half_call(true, b"secret", answer);
    let mut reply = None;
    assert_eq!(wiped_by(|| reply = Some(call.into_reply())), 6);
    assert!(taken(&seen).is_empty(), "not answered yet");
    let reply = reply.expect("set above");
    assert_eq!(reply.id(), 7);
    reply.send(Ok(b"done".to_vec()));
    assert_eq!(taken(&seen), [(7, Ok(b"done".to_vec()))]);
}

#[test]
fn a_reply_wipes_the_payload_before_it_answers() {
    let (seen, answer) = answers();
    let (call, _) = half_call(true, b"secret", answer);
    assert_eq!(wiped_by(|| call.reply(Ok(vec![1]))), 6);
    assert_eq!(taken(&seen), [(7, Ok(vec![1]))]);
}

#[test]
fn a_half_reply_answers_once() {
    let (seen, answer) = answers();
    let (call, _) = half_call(false, b"x", answer);
    let reply = call.into_reply();
    reply.send(Err(PluginError::UnknownMethod));
    assert_eq!(
        taken(&seen),
        [(7, Err(PluginError::UnknownMethod))],
        "once: the send, and nothing as the sent handle drops"
    );
}

#[test]
fn a_dropped_reply_answers_no_reply_code() {
    let (seen, answer) = answers();
    let (call, _) = half_call(false, b"x", answer);
    drop(call);
    assert_eq!(taken(&seen), [(7, failed("no reply"))]);
}

#[test]
fn a_reply_dropped_in_a_panic_says_panicked() {
    let (seen, answer) = answers();
    let (call, _) = half_call(false, b"x", answer);
    let ran = catch_unwind(AssertUnwindSafe(move || {
        let _held = call;
        std::panic::panic_any("a half's call panics");
    }));
    assert!(ran.is_err());
    assert_eq!(taken(&seen), [(7, failed("panicked"))]);
}

#[test]
fn a_cancelled_reply_answers_nothing() {
    let (seen, answer) = answers();
    let (call, cancelled) = half_call(true, b"x", Arc::clone(&answer));
    cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(call.is_cancelled());
    let reply = call.into_reply();
    assert!(reply.is_cancelled());
    assert_eq!(
        wiped_by(|| reply.send(Ok(b"late".to_vec()))),
        4,
        "a sensitive late reply is wiped"
    );
    let (call, cancelled) = half_call(false, b"x", answer);
    cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
    drop(call);
    assert!(taken(&seen).is_empty(), "neither sent nor dropped answers");
}

#[test]
fn half_call_debug_shows_no_payload() {
    let (_seen, answer) = answers();
    let (secret, _) = half_call(true, b"hunter2", Arc::clone(&answer));
    let shown = format!("{secret:?}");
    assert!(
        shown.contains("id: 7") && shown.contains("method: 3"),
        "{shown}"
    );
    assert!(!shown.contains("len"), "no length when sensitive: {shown}");
    assert!(
        !shown.contains("hunter2") && !shown.contains("104"),
        "{shown}"
    );
    let (plain, _) = half_call(false, b"abc", answer);
    let shown = format!("{plain:?}");
    assert!(shown.contains("len: 3"), "{shown}");
    assert!(!shown.contains("97"), "never the bytes: {shown}");
    let reply = plain.into_reply();
    assert!(format!("{reply:?}").contains("answered: false"));
    let events = HalfEvents::new(Arc::new(|_, _| {}));
    assert_eq!(format!("{events:?}"), "HalfEvents { .. }");
}

#[test]
fn half_events_go_to_the_hosts_end() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let events = HalfEvents::new(Arc::new(move |event, payload| {
        sink.lock().expect("events lock").push((event, payload));
    }));
    let copy = events.clone();
    std::thread::spawn(move || copy.emit(2, vec![5]))
        .join()
        .expect("the sending thread ends");
    events.emit(3, vec![6]);
    assert_eq!(
        *seen.lock().expect("events lock"),
        [(2, vec![5]), (3, vec![6])]
    );
}

#[test]
fn message_limit_and_is_sensitive_read_the_channel() {
    const PLAIN: Channel = Channel::plain("test.plain");
    const SET: Channel = Channel::secret("test.set").max_message(64);
    assert!(!PLAIN.is_sensitive());
    assert_eq!(PLAIN.message_limit(), 1 << 20, "the 1 MiB default");
    assert!(SET.is_sensitive());
    assert_eq!(SET.message_limit(), 64);
}

/// A half with only the required methods: the others do nothing.
struct Bare;

impl PlatformHalf for Bare {
    fn channel(&self) -> Channel {
        ECHO
    }

    fn call(&self, call: HalfCall) {
        call.reply(Ok(Vec::new()));
    }
}

#[test]
fn a_half_runs_one_call_at_a_time_by_default() {
    let half = Bare;
    assert_eq!(half.concurrency(), 1);
    assert_eq!(half.channel().name(), "test.echo");
    let (seen, answer) = answers();
    let (call, _) = half_call(false, b"", answer);
    half.call(call);
    half.cancel(7);
    half.listen(HalfEvents::new(Arc::new(|_, _| {})));
    half.unlisten();
    half.close();
    assert_eq!(taken(&seen), [(7, Ok(Vec::new()))]);
}
