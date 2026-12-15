//! `Https::send` from a worker thread, with `TestNative` as the platform half: what crosses the
//! channel for a reply, a deadline, a cancel, a closed bridge, a refused request and a missing
//! half, two calls in flight at once, and what `Debug` shows of each value on the way.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{CancelToken, NativeSide, Outgoing, PluginError, TestNative};
use framebind_test::TestApp;
use framebind_test::free_spy::watch;
use zeroize::Zeroizing;

use super::{allowing, app, encoded, make_in, reply_with, request_to};
use crate::request::dropped_on_this_thread;
use crate::{
    CHANNEL, Https, HttpsConfig, HttpsError, Method, Request, RequestFault, Response, wire,
};

/// How long a test waits for another thread before it fails instead of hanging; no call below
/// takes it.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// The status of every reply `reply_with` writes.
const STATUS: u16 = 200;

/// Text that must never appear in any `Debug` output: in the URL's path and query, a header
/// value, the request body, a kept response header's value and the response body.
const SECRET_PATH: &str = "/v1/private-path";
const SECRET_QUERY: &str = "q=hidden-query";
const SECRET_HEADER: &str = "Bearer hidden-token";
const SECRET_BODY: &[u8] = b"hidden-request-body";
const SECRET_KEPT: &str = "hidden-etag";
const SECRET_REPLY: &[u8] = b"hidden-response-body";

/// The marker text of the wipe test, in a request's URL, a header value and its body; a
/// `'static` literal, so the test holds no heap copy of it.
const MARKER: &str = "framebind-https-request-secret";

/// The configuration of every client here: `api.example.com` allowed, the default limits.
fn api() -> HttpsConfig {
    allowing(&["api.example.com"])
}

/// An app with `TestNative` installed by `set_answers`, and its client made from `config`.
fn client_with(
    config: HttpsConfig,
    set_answers: impl FnOnce(&TestNative),
) -> (TestApp, Arc<TestNative>, Https) {
    let mut app = app();
    let native = app.install_native(set_answers);
    let https = make_in(&mut app, config).expect("accepted");
    (app, native, https)
}

/// A platform half that answers every call with `reply_with(&[Some(SECRET_KEPT)], SECRET_REPLY)`.
fn answering(native: &TestNative) {
    native.answer(CHANNEL.name(), |_, _| {
        Ok(reply_with(&[Some(SECRET_KEPT)], SECRET_REPLY))
    });
}

/// A `POST` with a bearer header, a body and one kept header, each holding secret text.
fn secret_request() -> Request {
    let url = format!("https://api.example.com{SECRET_PATH}?{SECRET_QUERY}");
    request_to(Method::Post, &url)
        .header("Authorization", Zeroizing::new(SECRET_HEADER.to_owned()))
        .header("Content-Type", Zeroizing::new("text/plain".to_owned()))
        .keep_header("ETag")
        .body(Zeroizing::new(SECRET_BODY.to_vec()))
}

/// A `GET` the default configuration accepts.
fn plain_request() -> Request {
    request_to(Method::Get, "https://api.example.com/v1/items")
}

/// Sends `request` with `token` on a worker thread (a blocking call on the UI thread trips a
/// debug assertion); the result arrives on the receiver.
fn send_on_worker(
    https: &Https,
    request: Request,
    token: &CancelToken,
) -> Receiver<Result<Response, HttpsError>> {
    let (https, token) = (https.clone(), token.clone());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        // The test may have failed and dropped the receiver: nothing is left to tell.
        let _ = tx.send(https.send(request, &token));
    });
    rx
}

/// `send_on_worker`, then its result.
fn send_and_wait(
    https: &Https,
    request: Request,
    token: &CancelToken,
) -> Result<Response, HttpsError> {
    send_on_worker(https, request, token)
        .recv_timeout(HANG_GUARD)
        .expect("the call ends within the hang guard")
}

/// `result` with the response reduced to its status, for comparisons.
fn status_of(result: Result<Response, HttpsError>) -> Result<u16, HttpsError> {
    result.map(|response| response.status())
}

/// The id and the payload of the one `Call` in `sent`, and the ids of its `Cancel`s; any other
/// message, or a call on another channel or method, fails the test.
fn call_and_cancels(sent: &[Outgoing]) -> (u64, &[u8], Vec<u64>) {
    let mut call = None;
    let mut cancels = Vec::new();
    for message in sent {
        match message {
            Outgoing::Call {
                id,
                channel: "framebind.https",
                method: wire::SEND,
                sensitive: true,
                payload,
            } if call.is_none() => call = Some((*id, payload.as_slice())),
            Outgoing::Cancel {
                id,
                channel: "framebind.https",
            } => cancels.push(*id),
            other => panic!("unexpected {other:?}"),
        }
    }
    let (id, payload) = call.expect("one call was sent");
    (id, payload, cancels)
}

/// A native side that tells the test of each message, then hands it to `TestNative`, which
/// records it: so a test knows a `Call` was handed over without polling.
struct Announcing {
    native: Arc<TestNative>,
    sent: Mutex<Sender<()>>,
}

impl NativeSide for Announcing {
    fn send(&self, message: Outgoing) {
        self.native.send(message);
        let sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        // The test may be gone: nothing is left to tell.
        let _ = sent.send(());
    }
}

/// An app with a client and a `TestNative` that answers nothing, behind `Announcing`: the
/// receiver gets one message per message the native side gets.
fn silent_client() -> (TestApp, Arc<TestNative>, Https, Receiver<()>) {
    let (app, native, https) = client_with(api(), |_| {});
    let (tx, rx) = mpsc::channel();
    let announcing = Announcing {
        native: Arc::clone(&native),
        sent: Mutex::new(tx),
    };
    // Replaces the bare `TestNative` before any call: no call is pending to end.
    app.app()
        .plugin_bridge()
        .set_native(Arc::new(announcing) as Arc<dyn NativeSide>);
    (app, native, https, rx)
}

#[test]
fn a_reply_comes_back_as_a_response() {
    let (_app, native, https) = client_with(api(), answering);
    let response = send_and_wait(&https, secret_request(), &CancelToken::new()).expect("a reply");
    assert_eq!(response.status(), STATUS);
    assert_eq!(response.header("etag"), Some(SECRET_KEPT));
    assert_eq!(response.body(), SECRET_REPLY);
    let sent = native.take();
    let (_, payload, cancels) = call_and_cancels(&sent);
    let expected = encoded(&secret_request(), &https.config).expect("accepted");
    assert_eq!(payload, expected, "the encoded request crossed, whole");
    assert_eq!(cancels, [], "an answered call sends no cancel");
}

#[test]
fn the_deadline_ends_the_call_and_sends_cancel() {
    let (_app, native, https) = client_with(api(), |_| {});
    // 1 ms is the smallest deadline a request may carry.
    let request = plain_request().deadline(Duration::from_millis(1));
    let result = status_of(send_and_wait(&https, request, &CancelToken::new()));
    assert_eq!(result, Err(HttpsError::Timeout));
    let sent = native.take();
    let (id, payload, cancels) = call_and_cancels(&sent);
    assert_eq!(cancels, [id], "the timed-out call is cancelled");
    let expected = plain_request().deadline(Duration::from_millis(1));
    let expected = encoded(&expected, &https.config).expect("accepted");
    assert_eq!(payload, expected, "the wire carries the same deadline");
}

#[test]
fn the_configured_deadline_applies_without_one() {
    let config = HttpsConfig {
        deadline_ms: 1,
        ..api()
    };
    let (_app, native, https) = client_with(config, |_| {});
    let result = status_of(send_and_wait(&https, plain_request(), &CancelToken::new()));
    assert_eq!(result, Err(HttpsError::Timeout));
    let sent = native.take();
    let (id, payload, cancels) = call_and_cancels(&sent);
    assert_eq!(cancels, [id]);
    let expected = encoded(&plain_request(), &https.config).expect("accepted");
    assert_eq!(
        payload, expected,
        "the wire carries the configured deadline"
    );
}

/// A `GET` of `path` on the allowed host.
fn get(path: &str) -> Request {
    request_to(Method::Get, &format!("https://api.example.com{path}"))
}

/// The id of the one `Call` in `sent` whose payload is `request` encoded with `https`'s
/// configuration, and the ids of every `Cancel` in `sent`.
fn id_of(sent: &[Outgoing], request: &Request, https: &Https) -> (u64, Vec<u64>) {
    let expected = encoded(request, &https.config).expect("accepted");
    let mut ids = Vec::new();
    let mut cancels = Vec::new();
    for message in sent {
        match message {
            Outgoing::Call { id, payload, .. } if *payload == expected => ids.push(*id),
            Outgoing::Cancel { id, .. } => cancels.push(*id),
            _ => {}
        }
    }
    assert_eq!(ids.len(), 1, "one call carries the request");
    (ids[0], cancels)
}

/// The body of the response `result` brings, within the hang guard.
fn body_of(result: &Receiver<Result<Response, HttpsError>>) -> Vec<u8> {
    let response = result.recv_timeout(HANG_GUARD).expect("the call ends");
    response.expect("a reply").body().to_vec()
}

#[test]
fn two_workers_each_get_their_own_reply() {
    let (app, native, https, announced) = silent_client();
    let token = CancelToken::new();
    let first = send_on_worker(&https, get("/v1/first"), &token);
    let second = send_on_worker(&https, get("/v1/second"), &token);
    for _ in 0..2 {
        announced
            .recv_timeout(HANG_GUARD)
            .expect("each call is handed to the platform half");
    }
    let sent = native.take();
    let (first_id, cancels) = id_of(&sent, &get("/v1/first"), &https);
    let (second_id, _) = id_of(&sent, &get("/v1/second"), &https);
    // Answered in the other order: a reply finds its call by id, not by order.
    let bridge = app.app().plugin_bridge();
    bridge.reply(second_id, Ok(reply_with(&[], b"second body")));
    bridge.reply(first_id, Ok(reply_with(&[], b"first body")));
    assert_eq!(body_of(&first), b"first body");
    assert_eq!(body_of(&second), b"second body");
    assert_eq!(cancels, [], "an answered call sends no cancel");
}

#[test]
fn one_calls_deadline_ends_only_that_call() {
    let (app, native, https, announced) = silent_client();
    let token = CancelToken::new();
    let waiting = send_on_worker(&https, get("/v1/waiting"), &token);
    announced
        .recv_timeout(HANG_GUARD)
        .expect("the call is handed to the platform half");
    // 1 ms is the smallest deadline a request may carry.
    let short = || get("/v1/short").deadline(Duration::from_millis(1));
    let result = status_of(send_and_wait(&https, short(), &token));
    assert_eq!(result, Err(HttpsError::Timeout));
    let sent = native.take();
    let (short_id, cancels) = id_of(&sent, &short(), &https);
    let (waiting_id, _) = id_of(&sent, &get("/v1/waiting"), &https);
    assert_eq!(cancels, [short_id], "only the timed-out call is cancelled");
    let bridge = app.app().plugin_bridge();
    bridge.reply(waiting_id, Ok(reply_with(&[], b"still waiting")));
    assert_eq!(body_of(&waiting), b"still waiting");
}

#[test]
fn cancelling_the_token_ends_a_waiting_call() {
    let (_app, native, https, announced) = silent_client();
    let token = CancelToken::new();
    let result = send_on_worker(&https, plain_request(), &token);
    announced
        .recv_timeout(HANG_GUARD)
        .expect("the call is handed to the platform half");
    // The test thread is the UI thread (it made the app): a cancel on sign-out runs there.
    token.cancel();
    let result = status_of(result.recv_timeout(HANG_GUARD).expect("the call ends"));
    assert_eq!(result, Err(HttpsError::Cancelled));
    let sent = native.take();
    let (id, _, cancels) = call_and_cancels(&sent);
    assert_eq!(cancels, [id], "the platform half is told to stop the call");
}

#[test]
fn a_cancelled_token_sends_nothing() {
    let (_app, native, https) = client_with(api(), answering);
    let token = CancelToken::new();
    token.cancel();
    let result = status_of(send_and_wait(&https, plain_request(), &token));
    assert_eq!(result, Err(HttpsError::Cancelled));
    assert_eq!(native.take(), []);
}

#[test]
fn a_closed_bridge_is_closed() {
    let (app, native, https) = client_with(api(), answering);
    app.app().plugin_bridge().close();
    let result = status_of(send_and_wait(&https, plain_request(), &CancelToken::new()));
    assert_eq!(result, Err(HttpsError::Closed));
    assert_eq!(native.take(), []);
}

#[test]
fn closing_the_bridge_ends_a_waiting_call() {
    let (app, native, https, announced) = silent_client();
    let result = send_on_worker(&https, plain_request(), &CancelToken::new());
    announced
        .recv_timeout(HANG_GUARD)
        .expect("the call is handed to the platform half");
    app.app().plugin_bridge().close();
    let result = status_of(result.recv_timeout(HANG_GUARD).expect("the call ends"));
    assert_eq!(result, Err(HttpsError::Closed));
    let sent = native.take();
    let (_, _, cancels) = call_and_cancels(&sent);
    assert_eq!(cancels, [], "the host is gone: nothing is left to cancel");
}

#[test]
fn a_refused_request_sends_nothing() {
    let (_app, native, https) = client_with(api(), answering);
    let token = CancelToken::new();
    let other_host = request_to(Method::Get, "https://evil.example.com/v1/items");
    let result = status_of(send_and_wait(&https, other_host, &token));
    assert_eq!(result, Err(HttpsError::Refused(RequestFault::Host)));
    let body_on_get = plain_request()
        .header("Content-Type", Zeroizing::new("text/plain".to_owned()))
        .body(Zeroizing::new(b"x".to_vec()));
    let result = status_of(send_and_wait(&https, body_on_get, &token));
    assert_eq!(result, Err(HttpsError::Refused(RequestFault::Body)));
    assert_eq!(native.take(), []);
}

#[test]
fn no_platform_half_is_unavailable() {
    let mut app = app();
    let https = make_in(&mut app, api()).expect("accepted");
    let result = status_of(send_and_wait(&https, plain_request(), &CancelToken::new()));
    assert_eq!(result, Err(HttpsError::Unavailable));
}

#[test]
fn a_platform_error_maps_through_send() {
    let (_app, native, https) = client_with(api(), |native| {
        native.answer(CHANNEL.name(), |_, _| {
            Err(PluginError::Plugin {
                code: 3,
                message: "a fixed message".to_owned(),
            })
        });
    });
    let token = CancelToken::new();
    let result = status_of(send_and_wait(&https, plain_request(), &token));
    assert_eq!(result, Err(HttpsError::Tls));
    // A reply for a request that keeps no header, but with one entry: it does not decode.
    native.answer(CHANNEL.name(), |_, _| Ok(reply_with(&[Some("v")], b"")));
    let result = status_of(send_and_wait(&https, plain_request(), &token));
    assert_eq!(result, Err(HttpsError::Malformed));
}

/// Fails when `shown` holds any secret text of `secret_request` or of its reply.
fn assert_no_secret(shown: &str) {
    let secrets = [
        SECRET_PATH,
        SECRET_QUERY,
        SECRET_HEADER,
        SECRET_KEPT,
        std::str::from_utf8(SECRET_BODY).expect("ASCII"),
        std::str::from_utf8(SECRET_REPLY).expect("ASCII"),
        "hidden",
    ];
    for secret in secrets {
        assert!(!shown.contains(secret), "{secret:?} in {shown}");
    }
}

#[test]
fn debug_shows_no_header_or_body() {
    let (_app, native, https) = client_with(api(), answering);
    assert_no_secret(&format!("{https:?}"));
    let request = secret_request();
    let shown = format!("{request:?}");
    assert_no_secret(&shown);
    assert!(shown.contains("api.example.com"), "{shown}");
    let response = send_and_wait(&https, request, &CancelToken::new()).expect("a reply");
    let shown = format!("{response:?}");
    assert_no_secret(&shown);
    assert!(shown.contains("status: 200"), "{shown}");
    let sent = native.take();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let shown = format!("{:?}", sent[0]);
    assert!(shown.contains("sensitive: true"), "{shown}");
    assert!(
        !shown.contains("len") && !shown.contains("payload") && shown.ends_with(".. }"),
        "a sensitive call shows neither its payload nor its length: {shown}"
    );
}

/// A `POST` with `MARKER` in its URL's path, a header value and its body.
fn marked_request() -> Request {
    let url = format!("https://api.example.com/{MARKER}");
    request_to(Method::Post, &url)
        .header("Authorization", Zeroizing::new(format!("Bearer {MARKER}")))
        .header("Content-Type", Zeroizing::new("text/plain".to_owned()))
        .body(Zeroizing::new(MARKER.as_bytes().to_vec()))
}

#[test]
fn the_request_is_wiped_before_the_wait() {
    let dropped_at_call = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&dropped_at_call);
    let (_app, _native, https) = client_with(api(), move |native| {
        native.answer(CHANNEL.name(), move |_, _| {
            // Runs on the caller's thread, inside the call, before it waits for its answer.
            let dropped = dropped_on_this_thread();
            *seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(dropped);
            Ok(reply_with(&[], b""))
        });
    });
    let request = marked_request();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let token = CancelToken::new();
        let sent = watch(MARKER, || status_of(https.send(request, &token)));
        // The test may have failed and dropped the receiver: nothing is left to tell.
        let _ = tx.send(sent);
    });
    let (result, freed) = rx.recv_timeout(HANG_GUARD).expect("the call ends");
    assert_eq!(result, Ok(STATUS));
    let dropped = *dropped_at_call
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert_eq!(
        dropped,
        Some(1),
        "the request is gone before the call waits"
    );
    assert_eq!(
        freed, 0,
        "no block of the call's thread is freed holding the marker"
    );
}
