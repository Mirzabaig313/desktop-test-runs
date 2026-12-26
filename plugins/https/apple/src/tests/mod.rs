//! The engine with a fake session: every check before any connection, the request the session
//! gets, the reply built from its events, every error code, cancel, close and the wipes.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{HalfAnswer, HalfCall, HalfReply, PlatformHalf, PluginError, Writer};
use framebind_plugin_https::platform::{AllowedHosts, SEND};
use framebind_test::free_spy::{FreeSpy, watch};
use framebind_test::wire_vectors::hex_bytes;
use zeroize::Zeroizing;

use crate::DEFAULT_CONCURRENCY;
use crate::half::{HostSource, HttpsHalf};
use fake::Fake;

mod answer;
mod cancel;
mod challenge;
mod fake;
mod half;
mod logging;
mod replies;
mod requests;

// Counts the blocks freed while they still hold the marker text, so a test sees that a request
// or a reply is wiped before its block is freed. It passes every call to the system allocator.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The marker text of the wipe tests; a `'static` literal, so a test holds no heap copy of it.
pub(crate) const MARKER: &str = "framebind-https-apple-secret";

/// A hang guard only: every wait ends by the event it waits for.
const LONG: Duration = Duration::from_secs(10);

/// The allowed hosts of the vectors' default configuration.
const VECTOR_HOSTS: [&str; 2] = ["api.example.com", "api.example.com:8443"];

/// The answer a call got: the reply's bytes, wiped when the test drops them, or the error.
type Answer = Result<Zeroizing<Vec<u8>>, PluginError>;

/// Locks a test's mutex; a panic of another test thread does not hide this one's result.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The hex of the vector `name` of `plugins/https/wire-vectors.txt`, as bytes.
fn vector(name: &str) -> Vec<u8> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../wire-vectors.txt");
    let text = fs::read_to_string(&file).expect("the wire vectors are beside the crate");
    let hex = text
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(" => "))
        .unwrap_or_else(|| panic!("no vector {name}"));
    from_hex(hex)
}

/// The names of every vector line that starts with `prefix`.
fn vector_names(prefix: &str) -> Vec<String> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../wire-vectors.txt");
    let text = fs::read_to_string(&file).expect("the wire vectors are beside the crate");
    text.lines()
        .filter(|line| line.starts_with(prefix))
        .filter_map(|line| line.split(" => ").next())
        .map(str::to_owned)
        .collect()
}

/// `hex` as bytes, from lowercase hex with two digits a byte.
fn from_hex(hex: &str) -> Vec<u8> {
    hex_bytes(hex).unwrap_or_else(|e| panic!("{e}: {hex}"))
}

/// A half allowing `hosts` over `fake`, with the default concurrency.
fn half_over(fake: &Arc<Fake>, hosts: &[&str]) -> Arc<HttpsHalf> {
    let hosts = AllowedHosts::new(hosts).expect("the test's hosts pass the grammar");
    Arc::new(HttpsHalf::with_parts(
        HostSource::Given(hosts),
        DEFAULT_CONCURRENCY,
        Fake::opener(fake),
    ))
}

/// A half allowing the vectors' hosts over a new fake.
fn vector_half() -> (Arc<Fake>, Arc<HttpsHalf>) {
    let fake = Fake::new();
    let half = half_over(&fake, &VECTOR_HOSTS);
    (fake, half)
}

/// One call to a half, made as the host's pool makes it: `call` on a thread of its own, which
/// watches its frees for the marker.
struct Running {
    id: u64,
    cancelled: Arc<AtomicBool>,
    answers: Receiver<Answer>,
    returned: Receiver<u32>,
}

/// A call `id` of `method` with `payload` on the sensitive channel, whose answers go to `to`.
fn half_call(
    id: u64,
    method: u32,
    payload: Vec<u8>,
    to: Sender<Answer>,
) -> (HalfCall, Arc<AtomicBool>) {
    let cancelled = Arc::new(AtomicBool::new(false));
    let to = Mutex::new(to);
    let answer: HalfAnswer = Arc::new(move |_, result: Result<Vec<u8>, PluginError>| {
        let _ = lock(&to).send(result.map(Zeroizing::new));
    });
    let reply = HalfReply::new(id, true, Arc::clone(&cancelled), answer);
    (HalfCall::new(id, method, true, payload, reply), cancelled)
}

impl Running {
    /// Runs SEND call `id` with `payload` on `half`.
    fn send(half: &Arc<HttpsHalf>, id: u64, payload: Vec<u8>) -> Running {
        Running::start(half, id, SEND, payload)
    }

    fn start(half: &Arc<HttpsHalf>, id: u64, method: u32, payload: Vec<u8>) -> Running {
        let (answer_to, answers) = mpsc::channel();
        let (call, cancelled) = half_call(id, method, payload, answer_to);
        let (returned_to, returned) = mpsc::channel();
        let half = Arc::clone(half);
        thread::spawn(move || {
            let ((), freed) = watch(MARKER, || half.call(call));
            let _ = returned_to.send(freed);
        });
        Running {
            id,
            cancelled,
            answers,
            returned,
        }
    }

    /// Cancels the call as the host does: its flag first, then the half's `cancel`.
    fn cancel(&self, half: &HttpsHalf) {
        self.cancelled.store(true, Ordering::SeqCst);
        half.cancel(self.id);
    }

    /// Waits for `call` to return; the blocks it freed holding the marker.
    fn returned(&self) -> u32 {
        self.returned.recv_timeout(LONG).expect("the call returned")
    }

    /// Waits for `call` to return and gives its one answer: a call answers from its own thread,
    /// before it returns.
    fn answer(&self) -> Answer {
        let freed = self.returned();
        assert_eq!(freed, 0, "the call freed no block holding the marker");
        let answer = self.answers.try_recv().expect("the call answered");
        assert!(self.answers.try_recv().is_err(), "one answer per call");
        answer
    }

    /// Waits for `call` to return, and checks that it answered nothing.
    fn answers_nothing(&self) {
        let freed = self.returned();
        assert_eq!(freed, 0, "the call freed no block holding the marker");
        assert!(
            self.answers.try_recv().is_err(),
            "the call answered nothing"
        );
    }

    /// The error code of the call's answer.
    fn code(&self) -> i32 {
        match self.answer() {
            Err(PluginError::Plugin { code, .. }) => code,
            other => panic!("not a plugin error: {:?}", other.map(|bytes| bytes.len())),
        }
    }
}

/// The fields of a SEND request in the order of the wire, written as they are, with no check:
/// what any crate of an app can put on the channel.
#[derive(Debug, Clone)]
struct Wire {
    version: u8,
    host: String,
    port: u32,
    method: u8,
    path: String,
    headers: Vec<(String, Vec<u8>)>,
    kept: Vec<String>,
    connect_timeout_ms: u32,
    deadline_ms: u32,
    max_body_bytes: u32,
    body: Option<Vec<u8>>,
}

/// The method bytes of the wire.
const GET: u8 = 0;
const POST: u8 = 1;

impl Wire {
    /// A `method` request to `api.example.com` on port 443 for `path`, with the vectors'
    /// default limits and nothing else.
    fn to(method: u8, path: &str) -> Wire {
        Wire {
            version: 1,
            host: "api.example.com".to_owned(),
            port: 443,
            method,
            path: path.to_owned(),
            headers: Vec::new(),
            kept: Vec::new(),
            connect_timeout_ms: 10_000,
            deadline_ms: 30_000,
            max_body_bytes: 33_554_432,
            body: None,
        }
    }

    /// A `POST` to `/upload` with the marker in its query, `Authorization: Bearer <marker>`, a
    /// `Content-Type` and the marker as its body: a request whose copies the wipe tests look for.
    fn marked_post() -> Wire {
        let mut wire = Wire::to(POST, &format!("/upload?token={MARKER}"));
        wire.headers = vec![
            (
                "Authorization".to_owned(),
                format!("Bearer {MARKER}").into_bytes(),
            ),
            ("Content-Type".to_owned(), b"text/plain".to_vec()),
        ];
        wire.body = Some(MARKER.as_bytes().to_vec());
        wire
    }

    fn header(mut self, name: &str, value: &[u8]) -> Wire {
        self.headers.push((name.to_owned(), value.to_vec()));
        self
    }

    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(self.version)
            .str(&self.host)
            .u32(self.port)
            .u8(self.method)
            .str(&self.path);
        w.list_len(u32::try_from(self.headers.len()).expect("a test's few headers"));
        for (name, value) in &self.headers {
            w.str(name).bytes(value);
        }
        w.list_len(u32::try_from(self.kept.len()).expect("a test's few names"));
        for name in &self.kept {
            w.str(name);
        }
        w.u32(self.connect_timeout_ms)
            .u32(self.deadline_ms)
            .u32(self.max_body_bytes);
        match &self.body {
            None => w.none(),
            Some(body) => w.some().bytes(body),
        };
        w.finish()
    }
}
