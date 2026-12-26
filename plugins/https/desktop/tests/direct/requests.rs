//! The requests of both sides in turns, and one side alone in a process of its own.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use framebind_core::plugin::PlatformHalf as _;
use framebind_plugin_https_desktop::DEFAULT_CONCURRENCY;

use super::call::Running;
use super::client::{self, Client};
use super::memory;
use super::numbers::{Cost, row, verdict};
use super::process::{bounded_output, cpu_ms, load, peak_kib, resident_kib};
use super::server::{Folder, Server};
use super::wire::{Reply, Wire};
use super::{Answer, HttpsHalf, KEPT};

const MIB: usize = 1024 * 1024;
/// Each side's requests of one size, after the warm-up, unless [`COUNT`] names another number.
const REQUESTS: usize = 20;
const COUNT: &str = "FRAMEBIND_DIRECT_REQUESTS";
const WARM_UP: usize = 4;
/// The runs of each side in a process of its own.
const PROCESSES: usize = 5;
/// The requests of such a run.
const REQUESTS_ALONE: usize = 5;

/// The server, and its certificate in the two forms the sides take.
pub struct Place {
    pub port: u16,
    der: &'static [u8],
    #[cfg_attr(
        target_os = "windows",
        expect(dead_code, reason = "Windows trusts the certificate itself")
    )]
    pub pem: Vec<u8>,
}

impl Place {
    fn new(port: u16, der: &[u8]) -> Place {
        let folder = Folder::new();
        let file = folder.path().join("server.der");
        fs::write(&file, der).expect("the certificate");
        let made = Command::new("openssl")
            .args(["x509", "-inform", "DER", "-outform", "PEM", "-in"])
            .arg(&file)
            .output()
            .expect("openssl runs");
        assert!(made.status.success(), "the certificate in PEM");
        Place {
            port,
            der: Vec::leak(der.to_vec()),
            pem: made.stdout,
        }
    }

    fn of(server: &Server) -> Place {
        #[cfg(target_os = "windows")]
        server.trust();
        Place::new(server.port, &server.der)
    }

    fn half(&self) -> Arc<HttpsHalf> {
        let host = format!("localhost:{}", self.port);
        let half = HttpsHalf::new(&[&host], DEFAULT_CONCURRENCY).expect("an entry");
        Arc::new(half.with_lab_anchor(&host, self.der))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Half,
    Direct,
}

impl Side {
    fn name(self) -> &'static str {
        match self {
            Side::Half => "half",
            Side::Direct => "direct",
        }
    }
}

/// What the answer to a request is, before anything of it is copied.
enum Raw {
    Half(Vec<u8>),
    Direct(Answer),
}

impl Raw {
    fn answer(self) -> Answer {
        match self {
            Raw::Direct(answer) => answer,
            Raw::Half(bytes) => {
                let Reply { status, kept, body } = Reply::decode(&bytes);
                Answer { status, kept, body }
            }
        }
    }
}

/// Both clients, kept from request to request.
struct Clients {
    half: Option<Arc<HttpsHalf>>,
    direct: Option<Client>,
    /// Whether each request makes and closes a client of its own, and with it a connection.
    is_fresh: bool,
}

impl Clients {
    fn new(is_fresh: bool) -> Clients {
        Clients {
            half: None,
            direct: None,
            is_fresh,
        }
    }

    /// One request of `side`, and what it cost.
    fn get(&mut self, side: Side, place: &Place, path: &str) -> (Raw, Cost) {
        let (cpu, start) = (cpu_ms(), Instant::now());
        let raw = match side {
            Side::Half => self.get_half(place, path),
            Side::Direct => self.get_direct(place, path),
        };
        let wall = start.elapsed().as_secs_f64() * 1e3;
        let cost = Cost {
            wall,
            cpu: cpu_ms() - cpu,
        };
        (raw, cost)
    }

    fn get_half(&mut self, place: &Place, path: &str) -> Raw {
        let half = self.half.take().unwrap_or_else(|| place.half());
        let wire = KEPT
            .iter()
            .fold(Wire::get(place.port, path), |wire, name| wire.keep(name));
        let answered = Running::send(&half, 1, &wire).finished();
        if self.is_fresh {
            half.close();
        } else {
            self.half = Some(half);
        }
        match answered {
            Some(Ok(bytes)) => Raw::Half(bytes),
            Some(Err(error)) => panic!("the half answered {error:?}"),
            None => panic!("the half gave no answer"),
        }
    }

    /// On a thread of its own too, as the half's call.
    fn get_direct(&mut self, place: &Place, path: &str) -> Raw {
        let mut client = self.direct.take().unwrap_or_else(|| Client::new(place));
        // The client's own time limits end a call that hangs.
        let answer = thread::scope(|scope| scope.spawn(|| client.get(place, path)).join())
            .expect("the direct call returned");
        if !self.is_fresh {
            self.direct = Some(client);
        }
        Raw::Direct(answer)
    }
}

fn requests() -> usize {
    std::env::var(COUNT).map_or(REQUESTS, |count| count.parse().expect("a number"))
}

/// How the server sends a body.
struct Sent {
    /// What a row says of it.
    note: &'static str,
    /// The server's mode.
    mode: &'static str,
    /// The end of the path.
    query: &'static str,
    /// Whether the response names the body's length.
    is_named: bool,
}

const NAMED: Sent = Sent {
    note: "",
    mode: "serve",
    query: "",
    is_named: true,
};
const CHUNKED: Sent = Sent {
    note: ", HTTP/1.1, no length named",
    mode: "serve",
    query: "&chunked=1",
    is_named: false,
};
/// The half speaks HTTP/2 on Linux alone.
#[cfg(target_os = "linux")]
const HTTP2: Sent = Sent {
    note: ", HTTP/2, no length named",
    mode: "http2",
    query: "",
    is_named: false,
};
#[cfg(target_os = "linux")]
const EVERY_WAY: [Sent; 3] = [NAMED, CHUNKED, HTTP2];
#[cfg(target_os = "windows")]
const EVERY_WAY: [Sent; 2] = [NAMED, CHUNKED];

impl Sent {
    fn path(&self, bytes: usize) -> String {
        format!("/big?n={bytes}{}", self.query)
    }
}

/// The status and the kept headers of an answer whose body is the one the server sends as `sent`.
fn head_of_whole(answer: Answer, bytes: usize, sent: &Sent) -> (u32, Vec<Option<String>>) {
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body.len(), bytes);
    assert!(answer.body.iter().all(|&byte| byte == b'a'), "as sent");
    let has = [0, 1, 2].map(|at| answer.kept[at].is_some());
    assert_eq!(has[0], sent.is_named, "the length is named or not");
    assert!(has[0] || has[1], "a header the server sends is kept");
    assert!(!has[2], "and one it does not send is absent");
    (answer.status, answer.kept)
}

/// The requests of each side in turns; who goes first changes each time.
fn in_turns(mib: usize, place: &Place, sent: &Sent, is_fresh: bool, check: impl Fn(Side, usize)) {
    let bytes = mib * MIB;
    let connection = if is_fresh { "new" } else { "kept" };
    let what = format!("{mib} MiB, {connection} connection{}", sent.note);
    let mut clients = Clients::new(is_fresh);
    let mut costs: [Vec<Cost>; 2] = [Vec::new(), Vec::new()];
    let before = load();
    for turn in 0..WARM_UP + requests() {
        let mut order = [Side::Half, Side::Direct];
        if turn % 2 == 1 {
            order.reverse();
        }
        let heads = order.map(|side| {
            let (raw, cost) = clients.get(side, place, &sent.path(bytes));
            check(side, turn);
            if turn >= WARM_UP {
                costs[side as usize].push(cost);
            }
            // Read and freed before the other side's turn: an answer still held then moves where the
            // allocator puts the next one, and one side alone pays for new pages.
            head_of_whole(raw.answer(), bytes, sent)
        });
        #[cfg(target_os = "linux")]
        if let Some(direct) = &clients.direct {
            let made = direct.connections_made();
            assert_eq!(made, i64::from(turn == 0), "one connection is kept");
        }
        assert!(heads[0] == heads[1], "both sides got the same");
    }
    println!(
        "\n{what}: load before {} after {}",
        before.trim(),
        load().trim()
    );
    compare(&format!("{what}, time, ms"), &costs, |cost| cost.wall);
    compare(&format!("{what}, CPU time, ms"), &costs, |cost| cost.cpu);
}

/// Prints one measure of both sides' `runs`, the half's first, and how the two stand.
fn compare<T>(what: &str, runs: &[Vec<T>; 2], value: impl Fn(&T) -> f64) {
    let [half, direct] = [0, 1].map(|at| runs[at].iter().map(&value).collect::<Vec<_>>());
    row(what, Side::Half.name(), half.iter().copied());
    row(what, Side::Direct.name(), direct.iter().copied());
    verdict(what, &half, &direct);
}

#[test]
#[ignore = "a measurement: needs bun and openssl, and an idle machine"]
fn requests_in_turns() {
    memory::choose();
    println!("{}, {}", client::version(), memory::choice());
    let server = Server::start();
    let place = Place::of(&server);
    for mib in [1, 8, 32] {
        // A new half on Windows can use a connection another one left.
        if cfg!(target_os = "linux") {
            in_turns(mib, &place, &NAMED, true, |_, _| {});
        }
        in_turns(mib, &place, &NAMED, false, |_, _| {});
        in_turns(mib, &place, &CHUNKED, false, |_, _| {});
    }
}

/// The half speaks HTTP/2 on Linux alone. The server names no length, so neither side knows the
/// body's before its end.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "a measurement: needs bun and openssl, and an idle machine"]
fn requests_in_turns_over_http2() {
    memory::choose();
    let server = Server::run(HTTP2.mode, &[]);
    let place = Place::of(&server);
    for mib in [1, 8, 32] {
        let numbers = std::cell::RefCell::new([None, None]);
        in_turns(mib, &place, &HTTP2, false, |side, _| {
            // `h2 GET <path> <connection>`: every request of a side on one connection.
            let line = server.next_line();
            let number = line
                .strip_prefix("h2 GET ")
                .and_then(|l| l.rsplit(' ').next());
            let number: u32 = number.and_then(|n| n.parse().ok()).expect("HTTP/2");
            let first = *numbers.borrow_mut()[side as usize].get_or_insert(number);
            assert_eq!(number, first, "one connection is kept");
        });
    }
}

/// Names the side, the body's size and the server for a process that runs one side alone.
const ALONE: &str = "FRAMEBIND_DIRECT_ALONE";

/// Runs the test `name` in a process of its own with `task`, and gives its numbers.
pub fn alone(name: &str, task: &str) -> Vec<f64> {
    let mut command = Command::new(std::env::current_exe().expect("this program"));
    command
        .args(["--exact", "--ignored", "--nocapture", name])
        .env(ALONE, task)
        .stdin(Stdio::null());
    let text = bounded_output(&mut command);
    let line = text.lines().find_map(|line| line.split_once("numbers "));
    let (_, line) = line.expect("its numbers");
    line.split(' ')
        .map(|n| n.parse().expect("a number"))
        .collect()
}

fn task() -> Option<Vec<String>> {
    let task = std::env::var(ALONE).ok()?;
    Some(task.split('|').map(str::to_owned).collect())
}

fn side_named(name: &str) -> Side {
    match name {
        "half" => Side::Half,
        "direct" => Side::Direct,
        _ => panic!("a side"),
    }
}

/// One side's run for `requests_peak_memory`; alone it does nothing.
#[test]
#[ignore = "run by requests_peak_memory in a process of its own"]
fn one_side() {
    let Some(task) = task() else { return };
    memory::choose();
    let [side, bytes, path, port, der] = task.as_slice() else {
        panic!("a side, a size, a path, a port and a certificate");
    };
    let (side, bytes) = (side_named(side), bytes.parse().expect("a size"));
    let der = fs::read(Path::new(der)).expect("the certificate");
    let place = Place::new(port.parse().expect("a port"), &der);
    let mut clients = Clients::new(false);
    // The library, the TLS session and the connection are there before the first number.
    drop(clients.get(side, &place, "/hello"));
    let before = resident_kib();
    for _ in 0..REQUESTS_ALONE {
        let (raw, _) = clients.get(side, &place, path);
        let len = match &raw {
            Raw::Half(reply) => reply.len(),
            Raw::Direct(answer) => answer.body.len(),
        };
        assert!(len >= bytes);
    }
    println!("numbers {before} {} {}", peak_kib(), resident_kib());
}

#[test]
#[ignore = "a measurement: needs bun and openssl, and an idle machine"]
fn requests_peak_memory() {
    memory::choose();
    println!("{}", memory::choice());
    for sent in &EVERY_WAY {
        let server = Server::run(sent.mode, &[]);
        #[cfg(target_os = "windows")]
        server.trust();
        let folder = Folder::new();
        let der = folder.path().join("server.der");
        fs::write(&der, &server.der).expect("the certificate");
        // glibc maps a block over 32 MiB on its own always, and an 8 MiB one only until it was freed
        // once, so the two sizes ask different things of it.
        for mib in [1, 8, 32] {
            let mut runs: [Vec<Vec<f64>>; 2] = [Vec::new(), Vec::new()];
            for turn in 0..PROCESSES * 2 {
                let side = [Side::Half, Side::Direct][turn % 2];
                let (bytes, der) = (mib * MIB, der.display());
                let task = format!(
                    "{}|{bytes}|{}|{}|{der}",
                    side.name(),
                    sent.path(bytes),
                    server.port
                );
                runs[side as usize].push(alone("requests::one_side", &task));
            }
            for (at, measure) in ["before", "peak", "after"].iter().enumerate() {
                let what = format!("{mib} MiB{}, resident {measure}, MiB", sent.note);
                compare(&what, &runs, |run| run[at] / 1024.0);
            }
        }
    }
}

/// What the first half of a process costs beside loading and initialising the library by hand;
/// alone it does nothing.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "run by load_of_the_library in a process of its own"]
fn one_load() {
    let Some(task) = task() else { return };
    let before = resident_kib();
    let start = Instant::now();
    match side_named(&task[0]) {
        Side::Half => {
            let half = HttpsHalf::new(&["localhost:8443"], DEFAULT_CONCURRENCY);
            assert!(half.is_ok());
        }
        Side::Direct => client::load(),
    }
    let took = start.elapsed().as_secs_f64() * 1e3;
    println!("numbers {took} {}", resident_kib() - before);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "a measurement: needs an idle machine"]
fn load_of_the_library() {
    let mut runs: [Vec<Vec<f64>>; 2] = [Vec::new(), Vec::new()];
    for turn in 0..REQUESTS * 2 {
        let side = [Side::Half, Side::Direct][turn % 2];
        runs[side as usize].push(alone("requests::one_load", side.name()));
    }
    for (at, measure) in ["load, ms", "load, resident KiB"].iter().enumerate() {
        compare(measure, &runs, |run| run[at]);
    }
}
