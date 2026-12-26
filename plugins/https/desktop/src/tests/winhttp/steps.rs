//! The steps of a request over a fake WinHTTP: the whole of the engine and the rules, with a
//! server that answers from a script.

use std::sync::{Arc, Mutex};

use framebind_plugin_https::platform::{ErrorCode, SEND, TaskSpec};
use zeroize::Zeroizing;

use super::super::{
    DELETE, GET, IO, PATCH, POST, PUT, TOO_LARGE, VECTOR_HOSTS, Wire, code, half_on, lock,
};
use crate::engine::{Exchange, Stack, Transfer};
use crate::winhttp_rules::progress::{Operation, Progress, Report};
use crate::winhttp_rules::steps::{BUFFER_BYTES, Origin, RequestCalls, run_task};
use crate::winhttp_rules::text::WideText;
use framebind_test::plugin::half::HalfDriver;

const TIMEOUT: i32 = 2;
const TLS: i32 = 3;
/// `ERROR_WINHTTP_OPERATION_CANCELLED`, of a request that is closed.
const CANCELLED: u32 = 12_017;

/// What a fake server and its WinHTTP do.
#[derive(Clone)]
struct Script {
    head: String,
    /// The pieces of the body, then its end.
    body: Vec<Vec<u8>>,
    /// Answers for a step in place of its good end, by the step's name.
    faults: Vec<(&'static str, Fault)>,
    /// What WinHTTP says about who answered.
    origin: Result<Origin, u32>,
    /// The first try finds a connection that an earlier request kept, and `faults` are that try's.
    has_kept: bool,
    /// The half looks whether a write has a new connection.
    has_look: bool,
}

/// An answer that came from the server over TLS.
const FROM_THE_SERVER: Origin = Origin {
    is_a_proxys: false,
    has_certificate: true,
};

#[derive(Clone, Copy)]
enum Fault {
    /// The call itself fails.
    Refused(u32),
    /// The operation's report is this error.
    Failed(u32),
    /// No report comes.
    Silent,
    /// WinHTTP sends the request again before the good end.
    SentAgain,
    /// The report counts one byte less.
    Short,
    /// The report has no count.
    Uncounted,
}

fn answering(head: &str, body: &[&[u8]]) -> Script {
    Script {
        head: format!("{head}\r\n\r\n"),
        body: body.iter().map(|piece| piece.to_vec()).collect(),
        faults: Vec::new(),
        origin: Ok(FROM_THE_SERVER),
        has_kept: false,
        has_look: false,
    }
}

impl Script {
    fn on_a_kept_connection(mut self) -> Script {
        self.has_kept = true;
        self
    }

    fn with(mut self, step: &'static str, fault: Fault) -> Script {
        self.faults.push((step, fault));
        self
    }
}

/// One request's calls, each written to the log.
struct FakeCalls {
    script: Script,
    progress: Arc<Progress>,
    buffer: Vec<u8>,
    log: Arc<Mutex<Vec<String>>>,
}

impl FakeCalls {
    fn step(&self, name: &str, operation: Operation, count: usize) -> Result<(), u32> {
        let fault = self.script.faults.iter().find(|(step, _)| *step == name);
        let count = u32::try_from(count).expect("a test's few bytes");
        let report = |report| {
            assert!(!self.progress.take(report), "closed at its sending alone");
        };
        self.progress.start(operation, || {
            match fault.map(|(_, fault)| *fault) {
                None => report(Report::Done(operation, Some(count))),
                Some(Fault::Refused(error)) => return Err(error),
                Some(Fault::Failed(error)) => report(Report::Failed(error)),
                Some(Fault::Silent) => {}
                Some(Fault::SentAgain) => {
                    if self.progress.take(Report::Sending) {
                        self.note("closed".to_owned());
                        self.progress.give_up();
                        return Err(CANCELLED);
                    }
                    report(Report::Done(operation, Some(count)));
                }
                Some(Fault::Short) => report(Report::Done(operation, Some(count - 1))),
                Some(Fault::Uncounted) => report(Report::Done(operation, None)),
            }
            Ok(())
        })
    }

    fn note(&self, line: String) {
        lock(&self.log).push(line);
    }
}

impl RequestCalls for FakeCalls {
    fn send(&mut self, body_len: u32) -> Result<(), u32> {
        self.note(format!("send {body_len}"));
        if !self.script.has_kept {
            self.progress.take(Report::Connecting);
            self.progress.take(Report::Connected);
        }
        if self.progress.take(Report::Sending) {
            // As the callback does: the request is closed, and nothing of it goes out.
            self.note("closed".to_owned());
            self.progress.give_up();
            return Err(CANCELLED);
        }
        self.step("send", Operation::Send, 0)
    }

    fn write(&mut self, piece: &[u8]) -> Result<(), u32> {
        self.note(format!("write {}", piece.len()));
        self.step("write", Operation::Write, piece.len())
    }

    fn receive(&mut self) -> Result<(), u32> {
        self.note("receive".to_owned());
        self.step("receive", Operation::Receive, 0)
    }

    fn read(&mut self) -> Result<(), u32> {
        self.note("read".to_owned());
        self.buffer = if self.script.body.is_empty() {
            Vec::new()
        } else {
            self.script.body.remove(0)
        };
        self.step("read", Operation::Read, self.buffer.len())
    }

    fn origin(&mut self) -> Result<Origin, u32> {
        self.script.origin
    }

    fn head(&mut self) -> Result<WideText, u32> {
        Ok(Zeroizing::new(self.script.head.encode_utf16().collect()))
    }

    fn piece(&self, len: usize) -> Option<&[u8]> {
        self.buffer.get(..len)
    }
}

/// The half's client over the fake: what `winhttp` is over WinHTTP.
struct FakeWinHttp {
    script: Script,
    log: Arc<Mutex<Vec<String>>>,
}

impl Transfer for FakeWinHttp {
    fn perform(&self, task: &TaskSpec, exchange: &mut Exchange<'_>) -> Result<(), ErrorCode> {
        run_task(task, exchange, |is_again| {
            let progress = Arc::new(Progress::default());
            if self.script.has_look && task.method != c"GET" {
                progress.needs_a_new_connection();
            }
            let mut script = self.script.clone();
            if is_again {
                lock(&self.log).push("again".to_owned());
                if std::mem::take(&mut script.has_kept) {
                    script.faults.retain(|(step, _)| step.starts_with("again "));
                    for (step, _) in &mut script.faults {
                        *step = step.trim_start_matches("again ");
                    }
                }
            }
            let calls = FakeCalls {
                script,
                progress: Arc::clone(&progress),
                buffer: Vec::new(),
                log: Arc::clone(&self.log),
            };
            Ok((calls, progress))
        })
    }

    fn close(&self) {}
}

/// A driver of a half over `script`, and the log of its calls.
fn driver(script: Script) -> (HalfDriver, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let transfer = FakeWinHttp {
        script,
        log: Arc::clone(&log),
    };
    let stack = Stack::Ready(Arc::new(transfer));
    (
        HalfDriver::new(half_on(stack, &VECTOR_HOSTS, || false)),
        log,
    )
}

/// The code of the answer to `wire` over `script`, and the calls made.
fn failed(script: Script, wire: &Wire) -> (i32, Vec<String>) {
    let (driver, log) = driver(script);
    let code = code(&driver.call(SEND, wire.encode()));
    let calls = lock(&log).clone();
    (code, calls)
}

/// The body of a reply that keeps no header.
fn body_of(reply: &[u8]) -> &[u8] {
    &reply[13..]
}

fn with_body(method: u8, len: usize) -> Wire {
    Wire {
        body: Some(vec![7; len]),
        ..Wire::new(method).header("Content-Type", b"a/b")
    }
}

const OK: &str = "HTTP/1.1 200 OK";

#[test]
fn a_get_is_sent_and_read_to_its_end() {
    let (driver, log) = driver(answering(OK, &[b"ab", b"c"]));
    let reply = driver.call(SEND, Wire::new(GET).encode()).answer();
    assert_eq!(body_of(&reply.expect("a reply")), b"abc");
    let want = ["send 0", "receive", "read", "read", "read"];
    assert_eq!(*lock(&log), want);
}

#[test]
fn a_body_goes_out_once_in_pieces() {
    let len = 2 * BUFFER_BYTES + 1;
    for method in [POST, PUT, PATCH, DELETE] {
        let (driver, log) = driver(answering("HTTP/1.1 204 No", &[]));
        let sent = driver.call(SEND, with_body(method, len).encode());
        assert!(sent.answer().is_ok());
        let want = [
            format!("send {len}"),
            format!("write {BUFFER_BYTES}"),
            format!("write {BUFFER_BYTES}"),
            "write 1".to_owned(),
            "receive".to_owned(),
            "read".to_owned(),
        ];
        assert_eq!(*lock(&log), want, "method {method}");
    }
}

#[test]
fn a_call_to_resend_is_an_error() {
    // `ERROR_WINHTTP_RESEND_REQUEST`, from each step that can answer it.
    for (step, fault) in [
        ("send", Fault::Refused(12_032)),
        ("send", Fault::Failed(12_032)),
        ("receive", Fault::Refused(12_032)),
        ("receive", Fault::Failed(12_032)),
    ] {
        let script = answering(OK, &[]).with(step, fault);
        let (code, calls) = failed(script, &with_body(POST, 1));
        assert_eq!(code, IO, "{step}");
        let sends = calls.iter().filter(|call| call.starts_with("send"));
        assert_eq!(sends.count(), 1, "{step}");
    }
}

#[test]
fn a_write_winhttp_repeats_is_no_answer() {
    let again = || answering(OK, &[]).with("receive", Fault::SentAgain);
    for wire in [Wire::new(DELETE), with_body(POST, 1)] {
        let (code, calls) = failed(again(), &wire);
        assert_eq!(code, IO);
        assert_eq!(calls.last().map(String::as_str), Some("closed"));
    }
    let (driver, _) = driver(again());
    let get = driver.call(SEND, Wire::new(GET).encode());
    assert!(get.answer().is_ok(), "a `GET` can go out again");
}

#[test]
fn a_servers_challenge_and_redirect_are_the_answer() {
    for status in ["401 Denied", "407 Denied", "302 Found"] {
        let head = format!("HTTP/1.1 {status}\r\nLocation: /b\r\nWWW-Authenticate: Negotiate");
        let (driver, log) = driver(answering(&head, &[b"x"]));
        let reply = driver.call(SEND, with_body(POST, 1).encode()).answer();
        let reply = reply.expect("a reply");
        assert_eq!(
            reply[1..5],
            status[..3].parse::<u32>().expect("a status").to_le_bytes()
        );
        let sends = lock(&log)
            .iter()
            .filter(|call| call.starts_with("send"))
            .count();
        assert_eq!(sends, 1);
    }
}

#[test]
fn a_failed_step_ends_the_request() {
    // The first is a failed connection, which a write that began to go out never says.
    for (error, code) in [(12_029, IO), (12_002, TIMEOUT), (12_175, TLS), (12_030, IO)] {
        for step in ["send", "write", "receive", "read"] {
            for fault in [Fault::Refused(error), Fault::Failed(error)] {
                let mut script = answering(OK, &[b"a"]).with(step, fault);
                if step == "write" {
                    script = script.with("receive", Fault::Refused(12_019));
                }
                let (got, calls) = failed(script, &with_body(PUT, 1));
                assert_eq!(got, code, "{step} {error}");
                // Only a cut write goes on, to the answer the server may have sent.
                let after = if step == "write" && code == IO {
                    "receive"
                } else {
                    step
                };
                let last = calls.last().expect("a call");
                assert!(last.starts_with(after), "nothing after {after}: {calls:?}");
            }
        }
    }
}

#[test]
fn a_silent_step_ends_at_the_deadline() {
    for step in ["send", "write", "receive", "read"] {
        let script = answering(OK, &[b"a"]).with(step, Fault::Silent);
        let wire = Wire {
            deadline_ms: 1,
            ..with_body(POST, 1)
        };
        assert_eq!(failed(script, &wire).0, TIMEOUT, "{step}");
    }
}

#[test]
fn a_cancel_and_a_close_end_a_silent_step() {
    let (driver, log) = driver(answering(OK, &[]).with("receive", Fault::Silent));
    let call = driver.call(SEND, Wire::new(GET).encode());
    while !lock(&log).contains(&"receive".to_owned()) {
        std::thread::yield_now();
    }
    driver.cancel(&call);
    driver.wait_for_calls();
    assert!(
        call.try_answer().is_none(),
        "a cancelled call answers nothing"
    );

    let (driver, log) = self::driver(answering(OK, &[]).with("receive", Fault::Silent));
    let _call = driver.call(SEND, Wire::new(GET).encode());
    while !lock(&log).contains(&"receive".to_owned()) {
        std::thread::yield_now();
    }
    driver.close();
    driver.wait_for_calls();
}

#[test]
fn a_body_past_the_cap_stops_the_reads() {
    let pieces: [&[u8]; 3] = [b"abc", b"de", b"f"];
    let (code, calls) = failed(answering(OK, &pieces), &Wire::new(GET).cap(4));
    assert_eq!(code, TOO_LARGE);
    assert_eq!(calls, ["send 0", "receive", "read", "read"]);
    let (driver, _) = driver(answering(OK, &pieces));
    let whole = driver.call(SEND, Wire::new(GET).cap(6).encode());
    assert!(whole.answer().is_ok());
}

#[test]
fn a_count_that_lies_is_an_error() {
    let short = answering(OK, &[]).with("write", Fault::Short);
    assert_eq!(failed(short, &with_body(POST, 2)).0, IO);
}

#[test]
fn a_piece_with_no_count_is_written() {
    let (driver, _) = driver(answering(OK, &[]).with("write", Fault::Uncounted));
    let sent = driver.call(SEND, with_body(POST, BUFFER_BYTES + 1).encode());
    assert!(sent.answer().is_ok());
}

#[test]
fn a_proxys_answer_is_never_the_servers() {
    let origin = |is_a_proxys, has_certificate| {
        Ok(Origin {
            is_a_proxys,
            has_certificate,
        })
    };
    let refused = [
        origin(true, true),
        origin(true, false),
        origin(false, false),
        Err(12_009),
    ];
    for status in [200, 302, 401, 403, 404, 407, 503] {
        for origin in refused {
            let mut script = answering(&format!("HTTP/1.1 {status} x"), &[b"proxy"]);
            script.origin = origin;
            let (code, calls) = failed(script, &Wire::new(GET));
            assert_eq!(code, IO, "{status}");
            assert_eq!(calls, ["send 0", "receive"], "no byte of it is read");
        }
    }
}

#[test]
fn an_early_answer_to_a_large_body_is_kept() {
    for fault in [Fault::Refused(12_030), Fault::Failed(12_030)] {
        let script = answering("HTTP/1.1 401 Expired", &[b"x"]).with("write", fault);
        let (driver, log) = driver(script);
        let call = driver.call(SEND, with_body(POST, 3 * BUFFER_BYTES).encode());
        let reply = call.answer().expect("the server's answer");
        assert_eq!(reply[1..5], 401u32.to_le_bytes());
        let calls = lock(&log);
        assert_eq!(
            calls[1..3],
            [format!("write {BUFFER_BYTES}"), "receive".to_owned()]
        );
    }
    let resent = answering("HTTP/1.1 200 OK", &[])
        .with("write", Fault::Failed(12_030))
        .with("receive", Fault::SentAgain);
    assert_eq!(failed(resent, &with_body(POST, 1)).0, IO);
}

#[test]
fn a_cut_body_is_an_error() {
    let head = format!("{OK}\r\nContent-Length: 4");
    assert_eq!(failed(answering(&head, &[b"abc"]), &Wire::new(GET)).0, IO);
    // The request names an encoding, so the half reads the length of the bytes as sent.
    let head = format!("{head}\r\nContent-Encoding: gzip");
    let named = Wire::new(GET).header("Accept-Encoding", b"gzip");
    assert_eq!(failed(answering(&head, &[b"abc"]), &named).0, IO);
}

/// `ERROR_WINHTTP_CONNECTION_ERROR`, `ERROR_WINHTTP_INVALID_SERVER_RESPONSE` and
/// `ERROR_WINHTTP_OPERATION_CANCELLED`: a kept connection that the server closed with no answer.
const DEAD: [u32; 3] = [12_030, 12_152, CANCELLED];

#[test]
fn a_get_on_a_dead_connection_goes_out_again() {
    for error in DEAD {
        for (step, first) in [
            ("send", &["send 0"][..]),
            ("receive", &["send 0", "receive"]),
        ] {
            let script = answering(OK, &[b"ab"]).on_a_kept_connection();
            let (driver, log) = driver(script.with(step, Fault::Failed(error)));
            let reply = driver.call(SEND, Wire::new(GET).encode()).answer();
            assert_eq!(body_of(&reply.expect("a reply")), b"ab");
            let second = ["again", "send 0", "receive", "read", "read"];
            assert_eq!(*lock(&log), [first, &second[..]].concat(), "{step} {error}");
        }
    }
}

#[test]
fn the_second_try_is_the_last() {
    for error in DEAD {
        let script = answering(OK, &[b"ab"]).on_a_kept_connection();
        let script = script.with("receive", Fault::Failed(error));
        let script = script.with("again receive", Fault::Failed(error));
        let (code, calls) = failed(script, &Wire::new(GET));
        let want = ["send 0", "receive", "again", "send 0", "receive"];
        assert_eq!((code, calls), (IO, want.map(str::to_owned).to_vec()));
    }
}

#[test]
fn no_other_request_goes_out_again() {
    let once = |script: Script, wire: &Wire| {
        let (_, calls) = failed(script, wire);
        assert!(!calls.contains(&"again".to_owned()), "{calls:?}");
    };
    let kept = || answering(OK, &[b"ab"]).on_a_kept_connection();
    for error in DEAD {
        let dead = Fault::Failed(error);
        for method in [POST, PUT, PATCH, DELETE] {
            once(kept().with("receive", dead), &Wire::new(method));
            once(kept().with("receive", dead), &with_body(method, 3));
        }
        // Its own new connection failed.
        let get = Wire::new(GET);
        once(answering(OK, &[b"ab"]).with("receive", dead), &get);
        // Part of an answer came.
        once(kept().with("read", dead), &get);
    }
    // A time-out, a certificate that is not trusted, and an error the half does not know.
    for error in [12_002, 12_175, 12_999] {
        once(
            kept().with("receive", Fault::Failed(error)),
            &Wire::new(GET),
        );
    }
}

#[test]
fn a_write_given_a_kept_connection_is_not_sent_and_not_tried_again() {
    for method in [POST, PUT, PATCH, DELETE] {
        for (wire, send) in [
            (Wire::new(method), "send 0"),
            (with_body(method, 3), "send 3"),
        ] {
            let mut script = answering(OK, &[b"ab"]).on_a_kept_connection();
            script.has_look = true;
            let (code, calls) = failed(script, &wire);
            assert_eq!(code, IO, "{method}");
            assert_eq!(calls, [send, "closed"], "no byte of a body, no second try");
        }
    }
}

#[test]
fn the_look_lets_a_write_on_a_new_connection_through() {
    let mut script = answering(OK, &[b"ab"]);
    script.has_look = true;
    let (driver, log) = driver(script.clone());
    let sent = driver.call(SEND, with_body(POST, 3).encode());
    assert_eq!(body_of(&sent.answer().expect("a reply")), b"ab");
    assert_eq!(lock(&log)[..3], ["send 3", "write 3", "receive"]);
    // A `GET` keeps its second try.
    let dead = script
        .on_a_kept_connection()
        .with("receive", Fault::Failed(DEAD[0]));
    let (driver, _) = self::driver(dead);
    let got = driver.call(SEND, Wire::new(GET).encode());
    assert!(got.answer().is_ok());
}
