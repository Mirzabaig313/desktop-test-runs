//! The half with a fake transfer, on every host: each check before any I/O, the request the
//! transfer gets, the reply built from its events, every error code, cancel, close and the wipes;
//! libcurl's option table, error table and load steps, with no library; and the same of WinHTTP.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::{PluginError, Writer};
use framebind_plugin_https::platform::{AllowedHosts, ErrorCode, SEND, TaskSpec, accept};
use framebind_test::free_spy::FreeSpy;
use framebind_test::plugin::half::{CallTicket, HalfDriver};
use framebind_test::wire_vectors::hex_bytes;

use crate::DEFAULT_CONCURRENCY;
use crate::engine::{Exchange, Stack, Transfer};
use crate::half::HttpsHalf;

mod cancel;
mod half;
mod load;
mod logging;
mod replies;
mod requests;
mod settings;
mod winhttp;
mod wipes;

// Counts the blocks freed while they still hold the marker text, so a test sees that a request
// or a reply is wiped before its block is freed. It passes every call to the system allocator.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The marker text of the wipe tests; a `'static` literal, so a test holds no heap copy of it.
const MARKER: &str = "framebind-https-desktop-secret";

/// The allowed hosts of the vectors' default configuration.
const VECTOR_HOSTS: [&str; 2] = ["api.example.com", "api.example.com:8443"];

const IO: i32 = 4;
const TOO_LARGE: i32 = 5;
const REFUSED: i32 = 6;
const PLATFORM_STORES: i32 = 7;

/// Locks a test's mutex; a panic of another test thread does not hide this one's result.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Script = dyn Fn(&TaskSpec, &mut Exchange<'_>) -> Result<(), ErrorCode> + Send + Sync;

/// A transfer with no network: it counts the requests and plays a script to each.
struct Fake {
    script: Box<Script>,
    started: Mutex<usize>,
    closed: AtomicBool,
}

impl Fake {
    fn new(
        script: impl Fn(&TaskSpec, &mut Exchange<'_>) -> Result<(), ErrorCode> + Send + Sync + 'static,
    ) -> Arc<Fake> {
        Arc::new(Fake {
            script: Box::new(script),
            started: Mutex::new(0),
            closed: AtomicBool::new(false),
        })
    }

    /// Answers every request 204 with no body.
    fn no_content() -> Arc<Fake> {
        Fake::new(|_, exchange| {
            feed(exchange, &["HTTP/1.1 204 No Content", ""]);
            Ok(())
        })
    }

    fn started(&self) -> usize {
        *lock(&self.started)
    }
}

impl Transfer for Fake {
    fn perform(&self, task: &TaskSpec, exchange: &mut Exchange<'_>) -> Result<(), ErrorCode> {
        *lock(&self.started) += 1;
        (self.script)(task, exchange)
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

/// Hands `exchange` each header line as libcurl does, its CR LF included.
fn feed(exchange: &mut Exchange<'_>, lines: &[&str]) {
    for line in lines {
        let _ = exchange.header(format!("{line}\r\n").as_bytes());
    }
}

/// A half allowing `hosts` over `fake`, with `SSLKEYLOGFILE` unset.
fn half_over(fake: &Arc<Fake>, hosts: &[&str]) -> Arc<HttpsHalf> {
    let stack = Stack::Ready(Arc::clone(fake) as Arc<dyn Transfer>);
    half_on(stack, hosts, || false)
}

fn half_on(
    stack: Stack,
    hosts: &[&str],
    key_log_is_set: impl Fn() -> bool + Send + Sync + 'static,
) -> Arc<HttpsHalf> {
    let half = HttpsHalf::with_stack(
        hosts,
        DEFAULT_CONCURRENCY,
        |_| stack,
        Box::new(key_log_is_set),
    );
    Arc::new(half.expect("the test's hosts pass the grammar"))
}

/// A driver of a half allowing the vectors' hosts over `fake`.
fn driver_over(fake: &Arc<Fake>) -> HalfDriver {
    HalfDriver::new(half_over(fake, &VECTOR_HOSTS))
}

/// The answer to SEND `payload` through a half over `fake`.
fn answer_to(fake: &Arc<Fake>, payload: Vec<u8>) -> Result<Vec<u8>, PluginError> {
    driver_over(fake).call(SEND, payload).answer()
}

/// The error code of a call's answer.
fn code(ticket: &CallTicket) -> i32 {
    code_of(ticket.answer())
}

fn code_of(answer: Result<Vec<u8>, PluginError>) -> i32 {
    match answer {
        Err(PluginError::Plugin { code, .. }) => code,
        other => panic!("not a plugin error: {:?}", other.map(|bytes| bytes.len())),
    }
}

/// The text of `plugins/https/wire-vectors.txt`.
fn vectors() -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../wire-vectors.txt");
    fs::read_to_string(&file).expect("the wire vectors are beside the crate")
}

/// The name and the bytes of every vector line whose name starts with `prefix`, in order.
fn vectors_of(prefix: &str) -> Vec<(String, Vec<u8>)> {
    vectors()
        .lines()
        .filter(|line| line.starts_with(prefix))
        .filter_map(|line| line.split_once(" => "))
        .map(|(name, hex)| (name.to_owned(), hex_bytes(hex).expect("a vector's hex")))
        .collect()
}

fn vector(name: &str) -> Vec<u8> {
    let mut found = vectors_of(name);
    found.retain(|(found, _)| found == name);
    assert_eq!(found.len(), 1, "one vector {name}");
    found.remove(0).1
}

/// The fields of a SEND request in the order of the wire, written as they are, with no check:
/// what any crate of an app can put on the channel.
#[derive(Clone)]
pub(crate) struct Wire {
    version: u8,
    pub(crate) host: &'static str,
    pub(crate) port: u32,
    method: u8,
    path: String,
    headers: Vec<(&'static str, Vec<u8>)>,
    kept: Vec<&'static str>,
    pub(crate) connect_timeout_ms: u32,
    pub(crate) deadline_ms: u32,
    max_body_bytes: u32,
    pub(crate) body: Option<Vec<u8>>,
}

/// The method bytes of the wire.
pub(crate) const GET: u8 = 0;
pub(crate) const POST: u8 = 1;
const PUT: u8 = 2;
const PATCH: u8 = 3;
pub(crate) const DELETE: u8 = 4;

impl Wire {
    /// A `method` request to `api.example.com` on port 443 for `/a`, with the vectors' default
    /// limits and nothing else.
    pub(crate) fn new(method: u8) -> Wire {
        Wire {
            version: 1,
            host: "api.example.com",
            port: 443,
            method,
            path: "/a".to_owned(),
            headers: Vec::new(),
            kept: Vec::new(),
            connect_timeout_ms: 10_000,
            deadline_ms: 30_000,
            max_body_bytes: 33_554_432,
            body: None,
        }
    }

    pub(crate) fn header(mut self, name: &'static str, value: &[u8]) -> Wire {
        self.headers.push((name, value.to_vec()));
        self
    }

    fn keep(mut self, name: &'static str) -> Wire {
        self.kept.push(name);
        self
    }

    fn cap(mut self, bytes: u32) -> Wire {
        self.max_body_bytes = bytes;
        self
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(self.version)
            .str(self.host)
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

/// The task of `wire`, as the engine hands it to a transfer.
pub(crate) fn task_of(wire: &Wire) -> TaskSpec {
    let hosts = AllowedHosts::new(&VECTOR_HOSTS).expect("the vectors' hosts");
    let accepted = accept(wire.encode().into(), &hosts);
    accepted.expect("the request passes").task
}
