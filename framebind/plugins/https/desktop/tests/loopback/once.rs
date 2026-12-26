//! A write arrives once, on a connection of its own, whatever the server does with the connections
//! that reads left open and with the write's own; and a read's connection is used again. The server
//! (`once.ts`) counts what arrives.
//!
//! Every way that could make a write go out twice is met here: a kept connection that is dead, one
//! that dies as the write goes out, and the write's own closed after the headers, after half of the
//! body, and after all of it with no answer or with a 408, after which a client may send a request
//! again; each with and without a body. A second half in the
//! process has sessions of its own. `other_user.rs` adds a user of WinHTTP that is no half.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use framebind_plugin_https_desktop::HttpsHalf;

use super::anchored::trusting;
use super::call::Running;
use super::server::Server;
use super::wire::{Reply, Wire};

const SCRIPT: &str = include_str!("once.ts");
const PUT: u8 = 2;
const DELETE: u8 = 4;
/// More than one piece of a body, so half of it is out before the rest is asked for.
pub const LARGE: usize = 300_000;

pub fn server() -> Server {
    Server::run_script(SCRIPT, "once", &[], "localhost")
}

/// Each running call of a half has a number of its own.
fn next() -> u64 {
    static CALLS: AtomicU64 = AtomicU64::new(1);
    CALLS.fetch_add(1, Ordering::Relaxed)
}

/// Sends `wire`; the answer's status, or `None` for an error.
pub fn status(half: &Arc<HttpsHalf>, wire: &Wire) -> Option<u32> {
    let answer = Running::send(half, next(), wire).finished();
    let reply = answer.expect("an answer").ok()?;
    Some(Reply::decode(&reply).status)
}

/// What the test that runs did last, for [`Watch`].
static LAST: Mutex<String> = Mutex::new(String::new());

fn note(did: String) {
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = did;
}

/// Ends the program when a test runs longer than [`Watch::LIMIT`], and says where it stood: a hang
/// says nothing else, and holds a machine until someone stops it.
pub struct Watch(#[expect(dead_code, reason = "its drop ends the watch")] Sender<()>);

impl Watch {
    const LIMIT: Duration = Duration::from_secs(240);

    pub fn over(test: &'static str) -> Watch {
        note("began".to_owned());
        let (alive, ended) = channel();
        std::thread::spawn(move || {
            if ended.recv_timeout(Watch::LIMIT) == Err(RecvTimeoutError::Timeout) {
                let last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
                println!("HUNG: {test} after {:?}, last: {last}", Watch::LIMIT);
                std::process::exit(101);
            }
        });
        Watch(alive)
    }
}

/// [`status`] of a write to `target`, noted before and after.
pub fn send(half: &Arc<HttpsHalf>, target: &str, wire: &Wire) -> Option<u32> {
    note(format!("sent {target}"));
    let status = status(half, wire);
    note(format!("{target} ended with {status:?}"));
    status
}

/// One request as it arrived.
#[derive(Debug)]
pub struct Arrived {
    is_whole: bool,
    connection: u32,
    /// How many requests its connection had before.
    pub index: u32,
    pub method: String,
    target: String,
}

/// What arrived since the last look.
pub fn arrived(port: u16, half: &Arc<HttpsHalf>) -> Vec<Arrived> {
    // What a client gave up can still be on its way.
    std::thread::sleep(Duration::from_millis(100));
    let reply = Running::send(half, next(), &Wire::get(port, "/log")).reply();
    let text = String::from_utf8(reply.body).expect("text");
    let read = |line: &str| {
        let words: Vec<&str> = line.split(' ').collect();
        Arrived {
            is_whole: words[0] == "whole",
            connection: words[1].parse().expect("a number"),
            index: words[2].parse().expect("a number"),
            method: words[3].to_owned(),
            target: words[4].to_owned(),
        }
    };
    text.lines().map(read).collect()
}

/// A write to `path` with a number of its own, by which it is known when it arrives.
pub fn write(port: u16, path: &str, body: usize) -> (String, Wire) {
    let n = next();
    let target = format!("{path}?n={n}");
    let wire = if body == 0 {
        Wire::get(port, &target).method(if n.is_multiple_of(2) { DELETE } else { PUT })
    } else {
        Wire::post(port, &target, vec![0x61; body])
    };
    (target, wire)
}

/// What the tests count of the writes that were sent.
#[derive(Debug, Default)]
pub struct Counts {
    pub writes: usize,
    /// Writes to `/ok`, which answers, that ended in an error.
    pub unanswered: usize,
    /// Writes whose headers arrived.
    pub arrived: usize,
    /// Of them, on a connection that had a request before.
    pub on_kept: usize,
    /// Headers, or whole requests, that arrived a second time.
    pub twice: Vec<String>,
}

/// Counts `sent`, each write's target and whether it was answered, against what arrived.
pub fn count(sent: &BTreeMap<String, bool>, arrived: &[Arrived]) -> Counts {
    let mut counts = Counts {
        writes: sent.len(),
        unanswered: sent
            .iter()
            .filter(|(target, is_answered)| target.starts_with("/ok") && !**is_answered)
            .count(),
        ..Counts::default()
    };
    for target in sent.keys() {
        // Headers, or whole requests.
        let of = |is_whole| {
            let mine = arrived.iter().filter(|one| one.target == *target);
            mine.filter(move |one| one.is_whole == is_whole)
        };
        counts.arrived += of(false).count().min(1);
        counts.on_kept += of(false).filter(|one| one.index > 0).count();
        if of(false).count() > 1 || of(true).count() > 1 {
            counts.twice.push(target.clone());
        }
    }
    counts
}

/// Ends the readers beside a test's writes when it drops, on a failed test too.
pub struct Over<'a>(pub &'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// What a read did to its connection before a write goes out.
const BEFORE: [&str; 7] = [
    "/ok",
    "/last",
    "/closes?ms=0",
    "/closes?ms=1",
    "/closes?ms=3",
    "/drops?ms=0",
    "/drops?ms=2",
];

/// Where the write's own connection ends, and with which bodies.
pub const ENDS: [(&str, &[usize]); 5] = [
    ("/ok", &[0, 4, LARGE]),
    ("/die-head", &[0, 4, LARGE]),
    ("/die-half", &[LARGE]),
    ("/die-whole", &[0, 4, LARGE]),
    ("/408", &[0, 4, LARGE]),
];

/// Every write of [`ENDS`] after every read of [`BEFORE`], by the reading half and by another half
/// of the process.
fn every_end_after_every_read(rounds: usize) -> Counts {
    let server = server();
    let (reads, other) = (trusting(&server), trusting(&server));
    let mut sent = BTreeMap::new();
    for _ in 0..rounds {
        for before in BEFORE {
            for (path, bodies) in ENDS {
                for body in bodies {
                    for writes in [&reads, &other] {
                        // Its own connection could be the dead one of the read before.
                        let warm = status(&reads, &Wire::get(server.port, before));
                        // A reset can take the answer with it.
                        assert!(
                            warm == Some(200) || before.starts_with("/drops"),
                            "{before}"
                        );
                        let (target, wire) = write(server.port, path, *body);
                        let status = send(writes, &target, &wire);
                        let want = match path {
                            "/ok" => Some(200),
                            "/408" => Some(408),
                            _ => None,
                        };
                        // An error is counted, and is no other answer.
                        assert!(status.is_none() || status == want, "{path}: {status:?}");
                        sent.insert(target, status.is_some());
                    }
                }
            }
        }
    }
    let counts = count(&sent, &arrived(server.port, &other));
    println!("a write after every kind of read: {counts:?}");
    counts
}

/// 200 writes while four threads read, over connections that stay open, die or close.
fn writes_beside_readers() -> Counts {
    let server = server();
    let (reads, other) = (trusting(&server), trusting(&server));
    let is_over = AtomicBool::new(false);
    let mut sent = BTreeMap::new();
    std::thread::scope(|scope| {
        let _over = Over(&is_over);
        for reader in 0..4 {
            let (reads, is_over, port) = (&reads, &is_over, server.port);
            scope.spawn(move || {
                let mut n = reader;
                while !is_over.load(Ordering::SeqCst) {
                    n += 1;
                    // Mostly kept, so that a write has one to meet.
                    let path = if n % 4 == 0 {
                        BEFORE[n / 4 % BEFORE.len()]
                    } else {
                        "/ok"
                    };
                    // A `GET` whose connection dies twice is an error, and no matter here.
                    let _ = status(reads, &Wire::get(port, path));
                }
            });
        }
        for n in 0..200 {
            let (path, bodies) = ENDS[if n % 2 == 0 { 0 } else { n / 2 % ENDS.len() }];
            let half = if n % 3 == 0 { &other } else { &reads };
            let (target, wire) = write(server.port, path, bodies[n % bodies.len()]);
            let is_answered = send(half, &target, &wire).is_some();
            sent.insert(target, is_answered);
        }
    });
    let counts = count(&sent, &arrived(server.port, &other));
    println!("writes beside four readers: {counts:?}");
    counts
}

/// The promise alone: it holds on every Windows, and with a write that is given a kept connection.
#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn no_write_arrives_twice() {
    let _watch = Watch::over("no_write_arrives_twice");
    for counts in [every_end_after_every_read(3), writes_beside_readers()] {
        assert!(counts.twice.is_empty(), "sent twice: {:?}", counts.twice);
    }
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn every_write_arrives_on_a_connection_of_its_own() {
    let _watch = Watch::over("every_write_arrives_on_a_connection_of_its_own");
    for counts in [every_end_after_every_read(1), writes_beside_readers()] {
        assert_eq!(counts.on_kept, 0, "writes on a kept connection");
        assert_eq!(counts.arrived, counts.writes, "writes given up");
        assert_eq!(counts.unanswered, 0, "writes with no answer");
    }
}

/// The connections of the requests that arrived with `method`, or with any other than `GET`.
fn connections(arrived: &[Arrived], is_get: bool) -> BTreeSet<u32> {
    let heads = arrived.iter().filter(|one| !one.is_whole);
    let mine = heads.filter(|one| (one.method == "GET") == is_get);
    mine.map(|one| one.connection).collect()
}

/// Not for Windows 10 before 2004 and Windows Server 2019, where the half keeps no `GET`'s
/// connection.
#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn ten_reads_use_one_connection_and_ten_writes_ten() {
    let _watch = Watch::over("ten_reads_use_one_connection_and_ten_writes_ten");
    let server = server();
    let half = trusting(&server);
    let read = || assert_eq!(status(&half, &Wire::get(server.port, "/ok")), Some(200));
    let write = |body| {
        let (target, wire) = write(server.port, "/ok", body);
        assert_eq!(send(&half, &target, &wire), Some(200));
    };
    (0..10).for_each(|_| read());
    let seen = arrived(server.port, &half);
    assert_eq!(connections(&seen, true).len(), 1, "{seen:?}");
    for n in 0..10 {
        write(n % 2 * 4);
    }
    let seen = arrived(server.port, &half);
    assert_eq!(connections(&seen, false).len(), 10, "{seen:?}");
    for n in 0..10 {
        read();
        write(n % 2 * 4);
    }
    let seen = arrived(server.port, &half);
    let (reads, writes) = (connections(&seen, true), connections(&seen, false));
    assert_eq!((reads.len(), writes.len()), (1, 10), "{seen:?}");
    assert!(reads.is_disjoint(&writes), "{seen:?}");
}

/// The counts find what the tests above say is not there.
#[test]
fn a_second_arrival_and_a_kept_connection_are_counted() {
    let one = |is_whole, connection, index, target: &str| Arrived {
        is_whole,
        connection,
        index,
        method: "POST".to_owned(),
        target: target.to_owned(),
    };
    let sent = ["/ok?n=1", "/ok?n=2", "/ok?n=3", "/408?n=4", "/ok?n=5"];
    let sent = sent.map(|target| (target.to_owned(), target != "/ok?n=5"));
    let arrived = [
        one(false, 1, 0, "/ok?n=1"),
        one(true, 1, 0, "/ok?n=1"),
        // Its headers a second time, on another connection.
        one(false, 2, 0, "/ok?n=2"),
        one(false, 3, 0, "/ok?n=2"),
        one(true, 3, 0, "/ok?n=2"),
        one(false, 1, 1, "/ok?n=3"),
        // All of it a second time.
        one(true, 4, 0, "/408?n=4"),
        one(true, 5, 0, "/408?n=4"),
    ];
    let counts = count(&BTreeMap::from(sent), &arrived);
    assert_eq!(counts.twice, ["/408?n=4", "/ok?n=2"]);
    assert_eq!((counts.writes, counts.arrived), (5, 3));
    assert_eq!((counts.on_kept, counts.unanswered), (1, 1));
}
