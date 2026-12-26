//! What WinHTTP does with a kept connection, asked of the machine itself: which request gets one,
//! what goes out a second time when it dies, when its reports come, and what a new connection
//! costs. A probe: it prints and asserts little. Ignored by default; it needs `bun` and `openssl` and
//! puts a throwaway certificate into the machine's trusted roots, as an administrator:
//! `cargo test --release -p framebind-plugin-https-desktop --test pool -- --ignored --nocapture --test-threads=1`.
#![cfg(target_os = "windows")]

mod client;
mod server;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use client::{Act, Ask, Body, Handle, Setting, Told, session, ticks_per_us, try_on_request};
use server::{Seen, Server};
use windows::Win32::Networking::WinHttp;

const FIRST: u64 = WinHttp::WINHTTP_REQUEST_STAT_FLAG_FIRST_REQUEST as u64;
/// Cookies, redirects and authentication off, as the half has them.
const OFF: u32 = 0x7;
const NO_KEEP_ALIVE: u32 = 0x8;

fn features(value: u32) -> Setting {
    (WinHttp::WINHTTP_OPTION_DISABLE_FEATURE, vec![value])
}

/// A request that takes a connection with this mark alone, which none has.
fn marked() -> Setting {
    static MARKS: AtomicU32 = AtomicU32::new(1);
    let mark = MARKS.fetch_add(1, Ordering::Relaxed);
    let words = vec![0x4672_616D, 0x6542_696E, mark, 0, 1, 0];
    (WinHttp::WINHTTP_OPTION_MATCH_CONNECTION_GUID, words)
}

fn text(words: &str) -> Vec<u32> {
    let units: Vec<u16> = words.encode_utf16().chain([0]).collect();
    let pair = |pair: &[u16]| u32::from(pair[0]) | u32::from(*pair.get(1).unwrap_or(&0)) << 16;
    units.chunks(2).map(pair).collect()
}

/// Counts equal lines.
#[derive(Default)]
struct Counts(BTreeMap<String, u32>);

impl Counts {
    fn add(&mut self, line: String) {
        *self.0.entry(line).or_default() += 1;
    }

    fn show(&self) -> String {
        let each = self.0.iter().map(|(line, count)| format!("{count}x[{line}]"));
        each.collect::<Vec<_>>().join(" ")
    }
}

/// How a write is told apart from the reads whose connections are kept.
struct Mode {
    name: &'static str,
    /// The write has a session of its own.
    is_apart: bool,
    is_direct: bool,
    reads: Vec<Setting>,
    writes: Vec<Setting>,
    read: Vec<Setting>,
    write: Vec<Setting>,
    host: &'static str,
    is_marked: bool,
}

fn mode(name: &'static str) -> Mode {
    Mode {
        name,
        is_apart: false,
        is_direct: false,
        reads: vec![],
        writes: vec![],
        read: vec![features(OFF)],
        write: vec![features(OFF)],
        host: "localhost",
        is_marked: false,
    }
}

fn modes() -> Vec<Mode> {
    let close = || vec![features(OFF | NO_KEEP_ALIVE)];
    let most = || vec![(WinHttp::WINHTTP_OPTION_MAX_CONNS_PER_SERVER, vec![1000])];
    let apart = |name| Mode {
        is_apart: true,
        ..mode(name)
    };
    let pools = || vec![(WinHttp::WINHTTP_OPTION_DISABLE_GLOBAL_POOLING, vec![1])];
    let protocol = |flags| {
        let http = (WinHttp::WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, vec![flags]);
        vec![features(OFF), http]
    };
    vec![
        mode("same session, both keep"),
        Mode {
            write: close(),
            ..mode("same session, write keep-alive off")
        },
        apart("two sessions, both keep"),
        Mode {
            write: close(),
            ..apart("two sessions, write keep-alive off")
        },
        Mode {
            writes: most(),
            ..apart("two sessions, max conns set on the writes'")
        },
        Mode {
            reads: most(),
            ..apart("two sessions, max conns set on the reads'")
        },
        Mode {
            reads: most(),
            writes: most(),
            ..apart("two sessions, max conns set on both")
        },
        Mode {
            is_direct: true,
            ..apart("two sessions, the writes' with no proxy")
        },
        Mode {
            writes: vec![(WinHttp::WINHTTP_OPTION_SECURE_PROTOCOLS, vec![0x800])],
            ..apart("two sessions, the writes' for TLS 1.2 alone")
        },
        Mode {
            read: protocol(1),
            write: protocol(0),
            ..mode("same session, reads allow HTTP/2")
        },
        Mode {
            host: "LOCALHOST",
            ..mode("same session, the write's host in capitals")
        },
        Mode {
            write: vec![
                features(OFF),
                (
                    WinHttp::WINHTTP_OPTION_RESOLUTION_HOSTNAME,
                    text("localhost"),
                ),
            ],
            ..mode("same session, the write names its resolution host")
        },
        Mode {
            is_marked: true,
            ..mode("same session, the write asks for a mark")
        },
        Mode {
            reads: pools(),
            writes: pools(),
            ..apart("two sessions, pools of their own")
        },
    ]
}

fn get<'a>(session: &'a Handle, port: u16, path: &'a str, settings: &'a [Setting]) -> Ask<'a> {
    Ask {
        session,
        host: "localhost",
        port,
        verb: "GET",
        path,
        body: Body::None,
        settings,
        act: Act::Nothing,
    }
}

fn heads(seen: &[Seen]) -> Vec<&Seen> {
    seen.iter().filter(|seen| !seen.is_whole).collect()
}

struct Opened {
    reads: Handle,
    writes: Option<Handle>,
}

impl Opened {
    /// `None` where this Windows does not know an option of the mode.
    fn of(mode: &Mode) -> Option<Opened> {
        let (reads, set) = session(false, &mode.reads);
        let mut is_known = set.iter().all(Result::is_ok);
        let writes = mode.is_apart.then(|| {
            let (writes, set) = session(mode.is_direct, &mode.writes);
            is_known &= set.iter().all(Result::is_ok);
            writes
        });
        let of_writes = writes.as_ref().unwrap_or(&reads);
        let of_write = mode.write.iter().cloned().chain(mode.is_marked.then(marked));
        for setting in of_write {
            is_known &= try_on_request(of_writes, &setting).is_ok();
        }
        is_known.then_some(Opened { reads, writes })
    }

    fn write(&self, mode: &Mode, port: u16, body: Body, act: Act) -> Told {
        let mut settings = mode.write.clone();
        settings.extend(mode.is_marked.then(marked));
        let ask = Ask {
            verb: "POST",
            host: mode.host,
            body,
            act,
            ..get(
                self.writes.as_ref().unwrap_or(&self.reads),
                port,
                "/ok",
                &settings,
            )
        };
        ask.send()
    }
}

/// What this Windows and its options are.
fn describe() {
    let known = [
        ("IPV6_FAST_FALLBACK", 140, vec![1]),
        ("TCP_FAST_OPEN", 153, vec![1]),
        ("TLS_FALSE_START", 154, vec![1]),
        ("FAILED_CONNECTION_RETRIES", 162, vec![0, 0]),
        ("DISABLE_GLOBAL_POOLING", 195, vec![1]),
    ];
    for (name, option, value) in known {
        let (_session, set) = session(false, &[(option, value)]);
        println!("option {name} on a session: {:?}", set[0]);
    }
    let (session, _) = session(false, &[]);
    for (name, setting) in [
        ("MATCH_CONNECTION_GUID", marked()),
        ("RESOLUTION_HOSTNAME", (165, text("localhost"))),
        ("TCP_FAST_OPEN", (153, vec![1])),
        ("TLS_FALSE_START", (154, vec![1])),
    ] {
        let set = try_on_request(&session, &setting);
        println!("option {name} on a request: {set:?}");
    }
}

/// Each line is GET GET POST GET POST-with-a-body, each as `connection.request`, the connections
/// counted from the first of the round. A write that ends in `.0` was on a new connection.
#[test]
#[ignore = "a probe of this machine's WinHTTP"]
fn which_request_gets_a_kept_connection() {
    describe();
    let mut server = Server::start();
    for mode in modes() {
        let Some(sessions) = Opened::of(&mode) else {
            println!("mode {}: not known here", mode.name);
            continue;
        };
        let mut rounds = Counts::default();
        for _ in 0..5 {
            let port = server.new_port();
            let read = || get(&sessions.reads, port, "/ok", &mode.read).send();
            let empty = || sessions.write(&mode, port, Body::None, Act::Nothing);
            let full = || sessions.write(&mode, port, Body::Written(4), Act::Nothing);
            let told = [read(), read(), empty(), read(), full()];
            let seen = server.seen();
            let first = heads(&seen).first().map_or(0, |seen| seen.connection);
            let mut line = String::new();
            for seen in heads(&seen) {
                line += &format!("{}.{} ", seen.connection - first, seen.index);
            }
            for told in &told {
                if told.error != 0 {
                    line += &format!("error {} ", told.error);
                }
            }
            let stats = told[4].before_the_body;
            line += &match stats {
                Some(stats) => format!(
                    "said before the last body: index {} first {}",
                    stats.index,
                    stats.flags & FIRST != 0
                ),
                None => "no stats".to_owned(),
            };
            rounds.add(line);
        }
        println!("mode {}: {}", mode.name, rounds.show());
        println!("  beside 4 readers: {}", beside_readers(&mut server, &sessions, &mode, Act::Nothing));
    }
}

/// 200 writes while four threads read and keep their connections.
fn beside_readers(server: &mut Server, sessions: &Opened, mode: &Mode, act: Act) -> String {
    let port = server.new_port();
    let is_over = AtomicBool::new(false);
    let (reads, failed) = (AtomicU32::new(0), AtomicU32::new(0));
    let mut errors = Counts::default();
    let mut said_new = 0;
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !is_over.load(Ordering::SeqCst) {
                    let told = get(&sessions.reads, port, "/ok", &mode.read).send();
                    reads.fetch_add(1, Ordering::SeqCst);
                    failed.fetch_add(u32::from(told.error != 0), Ordering::SeqCst);
                }
            });
        }
        std::thread::sleep(Duration::from_millis(50));
        for n in 0..200 {
            let body = if n % 2 == 0 {
                Body::None
            } else {
                Body::Written(4)
            };
            let told = sessions.write(mode, port, body, act);
            said_new += u32::from(told.has_connected());
            errors.add(format!("error {} closed {}", told.error, told.is_closed));
        }
        is_over.store(true, Ordering::SeqCst);
    });
    let seen = server.seen();
    let writes: Vec<&Seen> = heads(&seen)
        .into_iter()
        .filter(|seen| seen.method == "POST")
        .collect();
    let kept = writes.iter().filter(|seen| seen.index > 0).count();
    format!(
        "{} writes arrived, {kept} on a kept connection, {said_new} reported CONNECTING; {}; {} reads, {} failed",
        writes.len(),
        errors.show(),
        reads.load(Ordering::SeqCst),
        failed.load(Ordering::SeqCst),
    )
}

const KINDS: [(&str, &str, Body); 4] = [
    ("GET", "GET", Body::None),
    ("POST none", "POST", Body::None),
    ("POST written", "POST", Body::Written(128 * 1024)),
    ("POST optional", "POST", Body::Optional(4)),
];

/// What the server got of one request whose connection dies: how often its headers and its whole
/// body arrived, the error, and whether a first try was on the kept connection.
#[test]
#[ignore = "a probe of this machine's WinHTTP"]
fn what_goes_out_again_when_a_connection_dies() {
    let mut server = Server::start();
    let settings = [features(OFF)];
    for retries in [None, Some(vec![0, 0])] {
        let option = retries.map(|value| (WinHttp::WINHTTP_OPTION_FAILED_CONNECTION_RETRIES, value));
        let (session, set) = session(false, option.as_slice());
        println!("retries set to none: {set:?}");
        for (is_kept, death, path, rounds) in [
            (true, "idle fin", "/ok", 3),
            (true, "idle hard", "/ok", 3),
            (true, "racing fin", "/ok", 25),
            (true, "racing hard", "/ok", 25),
            (true, "after the headers", "/die-head", 4),
            (true, "after half", "/die-half", 4),
            (true, "after the whole", "/die-whole", 4),
            (false, "after the headers", "/die-head", 4),
            (false, "after half", "/die-half", 4),
            (false, "after the whole", "/die-whole", 4),
        ] {
            for (kind, verb, body) in KINDS {
                if path == "/die-half" && !matches!(body, Body::Written(_)) {
                    continue;
                }
                let mut counts = Counts::default();
                for round in 0..rounds {
                    let port = server.new_port();
                    if is_kept {
                        let warm = get(&session, port, "/ok", &settings).send();
                        assert_eq!(warm.error, 0);
                        server.seen();
                    }
                    match death {
                        "idle fin" | "idle hard" => {
                            server.close_all(&death[5..]);
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        "racing fin" | "racing hard" => {
                            server.tell(&death[7..]);
                            // The close meets the request at another moment each time.
                            let start = Instant::now();
                            while start.elapsed() < Duration::from_micros(40 * round) {
                                std::hint::spin_loop();
                            }
                        }
                        _ => {}
                    }
                    let ask = Ask {
                        verb,
                        body,
                        ..get(&session, port, path, &settings)
                    };
                    let told = ask.send();
                    let seen = server.seen();
                    let places: Vec<u32> = heads(&seen).iter().map(|seen| seen.index).collect();
                    let whole = seen.iter().filter(|seen| seen.is_whole).count();
                    counts.add(format!("{places:?} whole {whole} error {}", told.error));
                }
                let on = if is_kept { "kept" } else { "new" };
                println!("{on}, {death}, {kind}: {}", counts.show());
            }
        }
    }
}

/// Whether a report comes before the bytes it is about, and what a close inside it stops.
#[test]
#[ignore = "a probe of this machine's WinHTTP"]
fn when_the_reports_come() {
    let mut server = Server::start();
    let (session, _) = session(false, &[]);
    let settings = [features(OFF)];
    for (status, name) in [
        (WinHttp::WINHTTP_CALLBACK_STATUS_SENDING_REQUEST, "SENDING"),
        (WinHttp::WINHTTP_CALLBACK_STATUS_REQUEST_SENT, "SENT"),
    ] {
        for is_kept in [true, false] {
            for (kind, verb, body) in KINDS {
                let mut counts = Counts::default();
                let mut reports = vec![];
                for _ in 0..6 {
                    let port = server.new_port();
                    if is_kept {
                        get(&session, port, "/ok", &settings).send();
                        server.seen();
                    }
                    let ask = Ask {
                        verb,
                        body,
                        act: Act::Sleep(status, Duration::from_millis(200)),
                        ..get(&session, port, "/ok", &settings)
                    };
                    let told = ask.send();
                    let seen = server.seen();
                    let first = heads(&seen).first().map(|seen| seen.at);
                    let when = match (first, told.slept_until) {
                        (Some(at), Some(until)) if at < until => "bytes during the report",
                        (Some(_), Some(_)) => "bytes after the report",
                        (_, None) => "no report",
                        (None, _) => "no bytes",
                    };
                    counts.add(format!("{when}, error {}", told.error));
                    reports = told.reports;
                }
                let on = if is_kept { "kept" } else { "new" };
                println!("{name}, {on}, {kind}: {}", counts.show());
                if status == WinHttp::WINHTTP_CALLBACK_STATUS_SENDING_REQUEST {
                    let reports: Vec<String> = reports.iter().map(|r| format!("{r:x}")).collect();
                    println!("  reports {}", reports.join(" "));
                }
            }
        }
    }
    for (kind, verb, body) in KINDS {
        let mut counts = Counts::default();
        for _ in 0..60 {
            let port = server.new_port();
            get(&session, port, "/ok", &settings).send();
            server.seen();
            let ask = Ask {
                verb,
                body,
                act: Act::CloseIfKept,
                ..get(&session, port, "/ok", &settings)
            };
            let told = ask.send();
            let arrived = heads(&server.seen()).len();
            counts.add(format!("arrived {arrived} closed {}", told.is_closed));
        }
        println!("closed in SENDING, {kind}: {}", counts.show());
    }
    let both = mode("same session, both keep");
    let sessions = Opened::of(&both).expect("no option");
    let line = beside_readers(&mut server, &sessions, &both, Act::CloseIfKept);
    println!("closed in SENDING beside 4 readers: {line}");
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// The parts of a request, each from one mark of `WINHTTP_REQUEST_TIME_ENTRY` to another.
const PARTS: [(&str, usize, usize); 9] = [
    ("proxy", 0, 1),
    ("acquire", 2, 4),
    ("name", 5, 6),
    ("tcp", 7, 8),
    ("tls leg 1", 9, 10),
    ("tls leg 2", 11, 12),
    ("tls all", 9, 17),
    ("answer waits", 21, 25),
    ("answer body", 25, 27),
];

/// What a new connection costs beside a kept one, in medians of 60, in microseconds.
#[test]
#[ignore = "a probe of this machine's WinHTTP"]
fn what_a_new_connection_costs() {
    let mut server = Server::start();
    let port = server.new_port();
    resumes_with_openssl(&server, port);
    let ticks = ticks_per_us();
    let (kept, new) = ([features(OFF)], [features(OFF | NO_KEEP_ALIVE)]);
    let false_start = [(WinHttp::WINHTTP_OPTION_TLS_FALSE_START, vec![1])];
    let old = [(WinHttp::WINHTTP_OPTION_SECURE_PROTOCOLS, vec![0x800])];
    // `None` opens a session for each request.
    let sides: [(&str, Option<&[Setting]>, &[Setting]); 5] = [
        ("kept", Some(&[]), &kept),
        ("new", Some(&[]), &new),
        ("new, false start", Some(&false_start), &new),
        ("new, TLS 1.2 alone", Some(&old), &new),
        ("new, session of its own", None, &new),
    ];
    let sessions = sides.map(|(_, settings, _)| settings.map(|settings| session(false, settings).0));
    for path in ["/big?n=5", "/big?n=1048576"] {
        let mut all: Vec<Vec<Told>> = sides.iter().map(|_| vec![]).collect();
        for _ in 0..62 {
            for (at, (_, _, settings)) in sides.iter().enumerate() {
                let own;
                let session = match &sessions[at] {
                    Some(session) => session,
                    None => {
                        own = session(false, &[]).0;
                        &own
                    }
                };
                all[at].push(get(session, port, path, settings).send());
            }
            server.seen();
        }
        for ((name, _, _), told) in sides.iter().zip(&all) {
            // The first two meet a cold client.
            let told = &told[2..];
            let of = |part: &dyn Fn(&Told) -> f64| median(told.iter().map(part).collect());
            let us = |time: Duration| time.as_secs_f64() * 1e6;
            let mut line = format!(
                "{path} {name}: all {:.0}, opening {:.0}, certificate {:.0}",
                of(&|told| us(told.took)),
                of(&|told| us(told.opening)),
                of(&|told| us(told.certificate)),
            );
            for (part, from, to) in PARTS {
                let took = of(&|told| told.times[to].saturating_sub(told.times[from]) as f64 / ticks);
                line += &format!(", {part} {took:.0}");
            }
            let mut said = Counts::default();
            for told in told {
                let flags = told.at_the_end.map(|stats| stats.flags);
                said.add(format!(
                    "flags {flags:?} tls {:#x} connected {} error {}",
                    told.tls,
                    told.has_connected(),
                    told.error
                ));
            }
            println!("{line}; {}", said.show());
        }
    }
    println!("flags: 1 TCP fast open, 2 TLS session resumed, 4 false start, 32 first request");
}

/// Whether the server resumes a session at all: without that, no client's could.
fn resumes_with_openssl(server: &Server, port: u16) {
    let file = server.folder().join("session.pem");
    for version in ["-tls1_2", "-tls1_3"] {
        for way in ["-sess_out", "-sess_in"] {
            let mut child = Command::new("openssl")
                .args(["s_client", "-connect", &format!("127.0.0.1:{port}")])
                .args(["-servername", "localhost", version, way])
                .arg(&file)
                .arg("-CAfile")
                .arg(server.certificate())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("openssl runs");
            // A server can send its ticket with its first answer. The end of its input ends the client.
            if let Some(mut input) = child.stdin.take() {
                let _ = input.write_all(b"GET /ok HTTP/1.1\r\nHost: localhost\r\n\r\n");
                let _ = input.flush();
                std::thread::sleep(Duration::from_millis(500));
            }
            let start = Instant::now();
            while child.try_wait().expect("a child").is_none() {
                if start.elapsed() > Duration::from_secs(5) {
                    let _ = child.kill();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let output = child.wait_with_output().expect("a child");
            let text = String::from_utf8_lossy(&output.stdout);
            let line = text
                .lines()
                .find(|line| line.starts_with("New,") || line.starts_with("Reused,"));
            println!("openssl {version} {way}: {}", line.unwrap_or("no session line"));
        }
    }
}
