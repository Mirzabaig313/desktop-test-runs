//! WinHTTP on this machine: every option alone, the context's life, a proxy's answers, and how fast
//! a request that is given up lets go. No test here leaves the machine: a server that never answers
//! and a proxy that refuses listen on the loopback, and the proxy is set on the test's own request.
//! Ignored by default, since they call the system's WinHTTP and most depend on its proxy settings;
//! run on Windows with
//! `cargo test -p framebind-plugin-https-desktop --lib winhttp::tests -- --ignored`.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use framebind_plugin_https::platform::{Accepted, AllowedHosts, ErrorCode, accept};
use windows::Win32::Networking::WinHttp;
use windows::core::PCWSTR;

use super::handle::{Handle, windows_build};
use super::request::{Context, Request, knows_marks, open_handles};
use super::{Sessions, Slot, WinHttpTransfer, open_with};
use crate::engine::{Exchange, Stop, Transfer};
use crate::tests::{DELETE, GET, POST, Wire, task_of};
use crate::winhttp_rules::progress::Bounds;
use crate::winhttp_rules::settings::{
    Apart, Connections, FIRST_MEASURED_BUILD, Role, Setting, kept_apart, request_settings,
    set_session,
};
use crate::winhttp_rules::steps::{RequestCalls, run};
use crate::winhttp_rules::text::{target, verb};
use crate::winhttp_rules::write_sessions::WriteSessions;

/// A hang guard only.
const LONG: Duration = Duration::from_secs(20);

/// A listener that takes each connection, hands it to the test and answers nothing.
fn silent_server() -> (u32, Receiver<TcpStream>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("bound").port();
    let (send, taken) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            if send.send(stream).is_err() {
                return;
            }
        }
    });
    (u32::from(port), taken)
}

fn accepted(port: u32) -> Accepted {
    let mut wire = Wire::new(GET)
        .header("X-A", b"a")
        .header("X-Empty", b"")
        .header("Authorization", b"Bearer x");
    wire.host = "localhost";
    wire.port = port;
    let hosts = AllowedHosts::new(&[&format!("localhost:{port}")]).expect("an entry");
    accept(wire.encode().into(), &hosts).unwrap_or_else(|_| panic!("it passes"))
}

/// Waits until WinHTTP gave the context back.
fn wait_for_the_end_of(context: &Weak<Context>) {
    let start = Instant::now();
    while context.strong_count() > 0 {
        assert!(start.elapsed() < LONG, "HANDLE_CLOSING came");
        std::thread::yield_now();
    }
}

/// The options of `table` that `set` finds refused, each with its number, its role and its error. A
/// refusal is a fault of one that protects, and of any other but for
/// `ERROR_WINHTTP_INVALID_OPTION`: this Windows does not know it.
fn refused(table: &[Setting], set: impl Fn(&Setting) -> Result<(), u32>) -> Vec<String> {
    let mut refused = Vec::new();
    for setting in table {
        let Err(error) = set(setting) else {
            continue;
        };
        if setting.role == Role::Protects || error != WinHttp::ERROR_WINHTTP_INVALID_OPTION {
            refused.push(format!("{setting:?}: error {error}"));
        }
    }
    refused
}

/// A session of each kind this Windows opens, with whether WinHTTP bounds its TLS versions.
fn each_session() -> Vec<(bool, Handle)> {
    let flags = [
        (true, WinHttp::WINHTTP_FLAG_SECURE_DEFAULTS),
        (false, WinHttp::WINHTTP_FLAG_ASYNC),
    ];
    let open = |(is_bounded, flags)| open_with(flags).map(|session| (is_bounded, session));
    flags.into_iter().filter_map(open).collect()
}

#[test]
#[ignore = "calls this machine's WinHTTP"]
fn each_option_alone_is_taken_or_unknown() {
    let sessions = each_session();
    assert!(sessions.iter().any(|(is_bounded, _)| !is_bounded));
    for (is_bounded, session) in &sessions {
        let mut table = Vec::new();
        let all = set_session(*is_bounded, |setting| {
            table.push(*setting);
            Ok(())
        });
        assert!(all.is_ok());
        let faults = refused(&table, |setting| session.set(setting));
        assert!(
            faults.is_empty(),
            "a session, bounded {is_bounded}: {faults:#?}"
        );
        let mark = knows_marks(session).then_some(1);
        for method in [GET, POST] {
            let task = task_of(&Wire::new(method));
            let target = target(&task).unwrap_or_else(|code| panic!("{code:?}"));
            let handles = open_handles(session, &target, &verb(task.method));
            let (_connection, request) = handles.expect("a request handle");
            let table = request_settings(&task, false, mark);
            let faults = refused(&table, |setting| request.set(setting));
            assert!(
                faults.is_empty(),
                "a request, bounded {is_bounded}: {faults:#?}"
            );
        }
    }
}

#[test]
#[ignore = "calls this machine's WinHTTP"]
fn secure_defaults_refuse_an_older_tls() {
    // `ERROR_ACCESS_DENIED`, as the `WinHttpOpen` page says.
    const ACCESS_DENIED: u32 = 5;
    let old = [WinHttp::WINHTTP_FLAG_SECURE_PROTOCOL_TLS1];
    for (is_bounded, session) in each_session() {
        let set = session.set_words(WinHttp::WINHTTP_OPTION_SECURE_PROTOCOLS, &old);
        let want = if is_bounded {
            Err(ACCESS_DENIED)
        } else {
            Ok(())
        };
        assert_eq!(set, want, "bounded {is_bounded}");
    }
}

/// A proxy that reads the head of each request it gets, hands it to the test, answers `status`
/// with a body and closes. After a 200 it sends bytes that are no TLS.
fn refusing_proxy(status: u32) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = listener.local_addr().expect("bound").to_string();
    let (send, heads) = channel();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            let (mut head, mut byte) = (Vec::new(), [0]);
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                head.push(byte[0]);
            }
            let text = String::from_utf8_lossy(&head).to_ascii_lowercase();
            let answer = format!(
                "HTTP/1.1 {status} Proxy\r\nX-Kept: proxy\r\nLocation: /b\r\n\
                 Proxy-Authenticate: Negotiate\r\nWWW-Authenticate: Negotiate\r\n\
                 Content-Length: 5\r\n\r\nproxy"
            );
            let _ = stream.write_all(answer.as_bytes());
            if send.send(text).is_err() {
                return;
            }
        }
    });
    (address, heads)
}

/// Sessions whose every request goes through the proxy at `address`, `host:port`; no setting of the
/// system or the user changes. A session that looks for its proxy, as the half's do, lets no request
/// name one: Windows Server 2022 and 2025 answer 12011, "cannot be set".
fn sessions_through(address: &str) -> Sessions {
    let address: Vec<u16> = address.encode_utf16().chain([0]).collect();
    let open_with = |flags| {
        // SAFETY: the address ends in a NUL and is live for the call; the other texts are null.
        let session = unsafe {
            WinHttp::WinHttpOpen(
                PCWSTR::null(),
                WinHttp::WINHTTP_ACCESS_TYPE_NAMED_PROXY,
                PCWSTR(address.as_ptr()),
                PCWSTR::null(),
                flags,
            )
        };
        Handle::new(session)
    };
    let open = || {
        // As the half's own: Windows Server 2019 does not know the first flag.
        let bounded = open_with(WinHttp::WINHTTP_FLAG_SECURE_DEFAULTS);
        let is_bounded = bounded.is_some();
        let session = bounded.or_else(|| open_with(WinHttp::WINHTTP_FLAG_ASYNC));
        let session = session.expect("a session with a proxy");
        let set = set_session(is_bounded, |setting| session.set(setting));
        let has_own_pool = set.unwrap_or_else(|code| panic!("{code:?}"));
        (session, has_own_pool)
    };
    let (reads, reads_apart) = open();
    let (writes, writes_apart) = open();
    let ways = Connections {
        has_own_pools: reads_apart && writes_apart,
        has_marks: knows_marks(&writes),
        build: windows_build(),
    };
    Sessions {
        reads,
        writes: WriteSessions::new(writes),
        ways,
    }
}

/// The request of `accepted`, whose server's name is never looked up: the proxy gets it. Its
/// session is the reads', which has the same proxy as the writes' and lives as long as `sessions`.
fn request_of(sessions: &Sessions, accepted: &Accepted) -> Request {
    let request = sessions.request(&sessions.reads, &accepted.task, false);
    request.unwrap_or_else(|code| panic!("{code:?}"))
}

fn accepted_write() -> Accepted {
    let mut wire = Wire::new(POST)
        .header("Authorization", b"Bearer app-token")
        .header("Content-Type", b"text/plain");
    wire.body = Some(b"app-body".to_vec());
    let hosts = AllowedHosts::new(&["api.example.com"]).expect("an entry");
    accept(wire.encode().into(), &hosts).unwrap_or_else(|_| panic!("it passes"))
}

#[test]
#[ignore = "calls this machine's WinHTTP"]
fn no_answer_of_a_proxy_is_the_servers() {
    for status in [200, 302, 401, 403, 404, 407, 503] {
        let (address, heads) = refusing_proxy(status);
        let sessions = sessions_through(&address);
        let accepted = accepted_write();
        let mut request = request_of(&sessions, &accepted);
        let (progress, stop) = (request.progress(), Stop::default());
        let bounds = Bounds::starting_now(&accepted.task);
        let mut exchange = Exchange::new(&accepted.kept, accepted.cap, &stop);
        let ended = run(
            &mut request,
            &progress,
            &bounds,
            &accepted.task,
            &mut exchange,
        );
        assert!(ended.is_err(), "{status} came back as an answer");
        drop(request);
        let head = heads.recv_timeout(LONG).expect("the proxy got a request");
        assert!(head.starts_with("connect api.example.com:443"), "{head}");
        for hidden in ["app-token", "app-body", "\r\nauthorization", "text/plain"] {
            assert!(!head.contains(hidden), "{head}");
        }
        assert!(!head.contains("proxy-authorization"), "{head}");
        assert!(
            heads.try_recv().is_err(),
            "{status} was met with one request"
        );
        assert!(progress.sendings() > 0, "this Windows reports no sending");
    }
}

#[test]
#[ignore = "calls this machine's WinHTTP"]
fn winhttp_names_a_proxys_answer() {
    let (address, _heads) = refusing_proxy(407);
    let sessions = sessions_through(&address);
    let accepted = accepted_write();
    let mut request = request_of(&sessions, &accepted);
    let bounds = Bounds::starting_now(&accepted.task);
    let progress = request.progress();
    assert_eq!(request.send(0), Ok(()));
    let sent = progress.wait(&bounds, || false);
    assert!(sent.is_ok(), "a refused tunnel ends the send: {sent:?}");
    assert_eq!(request.receive(), Ok(()));
    let received = progress.wait(&bounds, || false);
    assert!(received.is_ok(), "or the receive: {received:?}");
    let origin = request.origin();
    let origin = origin.unwrap_or_else(|error| panic!("option 104: error {error}"));
    assert!(!origin.has_certificate, "{origin:?}");
    assert!(origin.is_a_proxys, "{origin:?}");
}

#[test]
#[ignore = "calls this machine's WinHTTP"]
fn an_unsent_request_gives_its_context_back() {
    let sessions = Sessions::open().expect("a session");
    let request = Request::open(&sessions.reads, &accepted(443).task, false, None);
    let request = request.unwrap_or_else(|code| panic!("{code:?}"));
    let context = request.context_for_test();
    assert_eq!(context.strong_count(), 2, "the request's and the handle's");
    drop(request);
    wait_for_the_end_of(&context);
}

#[test]
#[ignore = "calls this machine's WinHTTP"]
fn a_request_closed_in_flight_gives_its_context_back() {
    let (port, taken) = silent_server();
    let sessions = Sessions::open().expect("a session");
    let request = Request::open(&sessions.reads, &accepted(port).task, false, None);
    let mut request = request.unwrap_or_else(|code| panic!("{code:?}"));
    let context = request.context_for_test();
    assert_eq!(request.send(0), Ok(()));
    let mut stream = taken.recv_timeout(LONG).expect("WinHTTP connects");
    // The handshake's first bytes: the operation runs.
    assert!(stream.read(&mut [0; 16]).expect("bytes") > 0);
    assert!(request.piece(1).is_none(), "the buffer is WinHTTP's");
    let start = Instant::now();
    drop(request);
    assert!(start.elapsed() < Duration::from_secs(1));
    wait_for_the_end_of(&context);
}

#[test]
#[ignore = "calls this machine's WinHTTP"]
fn a_close_beside_a_request_returns_at_once() {
    let (port, taken) = silent_server();
    let transfer = Arc::new(WinHttpTransfer::new());
    let running = Arc::clone(&transfer);
    let (stop, ended) = (Arc::new(Stop::default()), channel());
    let stopped = Arc::clone(&stop);
    std::thread::spawn(move || {
        let accepted = accepted(port);
        let mut exchange = Exchange::new(&accepted.kept, accepted.cap, &stopped);
        let _ = ended.0.send(running.perform(&accepted.task, &mut exchange));
    });
    let _stream = taken.recv_timeout(LONG).expect("WinHTTP connects");
    let start = Instant::now();
    stop.set();
    transfer.close();
    assert!(start.elapsed() < Duration::from_secs(1));
    let ended = ended.1.recv_timeout(LONG).expect("the request ends");
    assert_eq!(ended, Err(ErrorCode::Io));
    assert!(matches!(*transfer.lock(), Slot::Closed));
    let accepted = accepted(port);
    let late = Stop::default();
    let mut exchange = Exchange::new(&accepted.kept, accepted.cap, &late);
    let refused = transfer.perform(&accepted.task, &mut exchange);
    assert_eq!(refused, Err(ErrorCode::Io));
}

/// The session closes before the write's answer, so a slow close would make the answer late.
#[test]
#[ignore = "calls this machine's WinHTTP"]
fn a_write_given_up_while_it_connects_takes_its_session_along() {
    // Room for a closed port of `::1` before the server's address, which takes an older Windows
    // half a second.
    const BOUND_MS: u32 = 2_000;
    let (port, taken) = silent_server();
    let transfer = WinHttpTransfer::new();
    let mut wire = Wire::new(POST);
    (wire.host, wire.port) = ("localhost", port);
    (wire.connect_timeout_ms, wire.deadline_ms) = (BOUND_MS, 60_000);
    let hosts = AllowedHosts::new(&[&format!("localhost:{port}")]).expect("an entry");
    let accepted = accept(wire.encode().into(), &hosts).unwrap_or_else(|_| panic!("it passes"));
    let sessions = transfer.sessions().expect("the sessions");
    assert_eq!(sessions.writes.spares(), 1);
    for round in 0..3 {
        let stop = Stop::default();
        let mut exchange = Exchange::new(&accepted.kept, accepted.cap, &stop);
        let start = Instant::now();
        let ended = transfer.perform(&accepted.task, &mut exchange);
        let late = start
            .elapsed()
            .saturating_sub(Duration::from_millis(BOUND_MS.into()));
        assert_eq!(ended, Err(ErrorCode::Timeout), "round {round}");
        assert!(late < Duration::from_secs(1), "round {round}: {late:?}");
        assert_eq!(sessions.writes.spares(), 0, "round {round}");
        taken.recv_timeout(LONG).expect("WinHTTP connects");
    }
}

#[test]
#[ignore = "calls this machine's WinHTTP"]
fn this_windows_keeps_writes_apart_as_its_build_says() {
    let ways = Sessions::open().expect("a session").ways;
    let want = match ways.build {
        // Windows 10 to 1909, Windows Server 2019 among it.
        17_763..=18_363 => Apart::Nothing,
        // Windows 10 from 2004 on, and Windows Server 2022.
        19_041..=20_348 => Apart::BySession,
        // Windows 11, Windows Server 2025 among it.
        22_000.. => Apart::ByOption,
        other => panic!("no known Windows: build {other}"),
    };
    assert_eq!(kept_apart(ways), want, "{ways:?}");
}

/// The look asks for both reports before the sending.
#[test]
#[ignore = "calls this machine's WinHTTP"]
fn a_new_connection_is_reported_before_the_sending() {
    let accepted = accepted_write();
    for round in 0..20 {
        let (address, heads) = refusing_proxy(407);
        let mut sessions = sessions_through(&address);
        sessions.ways = NO_OPTION;
        let mut request = request_of(&sessions, &accepted);
        let bounds = Bounds::starting_now(&accepted.task);
        let progress = request.progress();
        assert_eq!(request.send(0), Ok(()), "round {round}");
        let sent = progress.wait(&bounds, || false);
        assert!(sent.is_ok(), "round {round}, wrongly closed: {sent:?}");
        assert!(heads.recv_timeout(LONG).is_ok_and(|head| !head.is_empty()));
    }
}

/// The ways of Windows 10 2004 and Windows Server 2022: neither option, so a write's reports are
/// looked at.
const NO_OPTION: Connections = Connections {
    has_own_pools: false,
    has_marks: false,
    build: FIRST_MEASURED_BUILD,
};

/// The close inside a report, with the write's new connection hidden from the look. The proxy
/// stands for the server and refuses the tunnel, so what can leave is its `CONNECT`, which names the
/// server's host and port and is out before the report. That a close stops a write itself on a kept
/// connection is `every_write_arrives_on_a_connection_of_its_own`'s, with reads and writes in one
/// session.
#[test]
#[ignore = "calls this machine's WinHTTP"]
fn a_write_with_no_new_connection_is_closed_in_the_report() {
    let mut empty = Wire::new(DELETE);
    empty.host = "api.example.com";
    let hosts = AllowedHosts::new(&["api.example.com"]).expect("an entry");
    let empty = accept(empty.encode().into(), &hosts).unwrap_or_else(|_| panic!("it passes"));
    for accepted in [accepted_write(), empty] {
        for round in 0..50 {
            let (address, heads) = refusing_proxy(407);
            let mut sessions = sessions_through(&address);
            sessions.ways = NO_OPTION;
            let mut request = request_of(&sessions, &accepted);
            let context = request.context_for_test();
            let (progress, stop) = (request.progress(), Stop::default());
            progress.hide_new_connections();
            let bounds = Bounds::starting_now(&accepted.task);
            let mut exchange = Exchange::new(&accepted.kept, accepted.cap, &stop);
            let start = Instant::now();
            let ended = run(
                &mut request,
                &progress,
                &bounds,
                &accepted.task,
                &mut exchange,
            );
            assert_eq!(ended, Err(ErrorCode::Io), "round {round}");
            assert!(start.elapsed() < LONG, "at once, not at a bound");
            assert!(progress.was_given_up(), "round {round}, not by the look");
            drop(request);
            // `HANDLE_CLOSING`: the handle was closed, and once.
            wait_for_the_end_of(&context);
            // The proxy hands over an empty head when the connection closes with no byte.
            let head = heads.recv_timeout(Duration::from_millis(500));
            let head = head.unwrap_or_default();
            assert!(
                head.is_empty() || head.starts_with("connect api.example.com:443 "),
                "round {round}: {head}"
            );
            for hidden in ["app-token", "app-body", "authorization", "text/plain"] {
                assert!(!head.contains(hidden), "round {round}: {head}");
            }
        }
    }
}
