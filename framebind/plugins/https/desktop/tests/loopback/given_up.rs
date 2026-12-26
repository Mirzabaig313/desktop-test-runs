//! A write that ends while its connection is being made leaves nothing that the next write is
//! wrongly refused for. WinHTTP can finish such a connection on its own and keep it in the pool of
//! its session, where it is new to nobody and reported to nobody.
//!
//! Before Windows 10 2004 the sessions of a process share one pool, so there a later write can be
//! refused, and says so with an error.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write as _};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use framebind_plugin_https_desktop::HttpsHalf;

use super::TIMEOUT;
use super::call::Running;
use super::once::{Watch, arrived, count, send, server, status, write};
use super::wire::Wire;

/// How long the slow port keeps a connection before its first byte goes on.
const DELAY: Duration = Duration::from_millis(300);
/// How long a thread of the port waits before it looks whether the port is closed.
const LOOK: Duration = Duration::from_millis(50);
/// The first build whose sessions have pools of their own.
const FIRST_WITH_OWN_POOLS: u32 = 19_041;

/// A port that leads to a server, some of whose handshakes wait [`DELAY`]. It ends with its threads
/// when it drops, and has to drop before the server does.
struct SlowPort {
    port: u16,
    ways: Arc<Ways>,
    threads: Vec<(SocketAddr, JoinHandle<()>)>,
}

/// What the port's threads share.
struct Ways {
    server: u16,
    /// How many connections to come are slow.
    slow: AtomicU64,
    is_over: AtomicBool,
}

impl SlowPort {
    fn to(server: u16) -> SlowPort {
        let ways = Arc::new(Ways {
            server,
            slow: AtomicU64::new(0),
            is_over: AtomicBool::new(false),
        });
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("bound").port();
        // `localhost` names ::1 first, and a closed port of it takes time on an older Windows.
        let listeners = [Some(listener), TcpListener::bind(("::1", port)).ok()];
        let start = |listener: TcpListener| {
            let address = listener.local_addr().expect("bound");
            let ways = Arc::clone(&ways);
            (address, thread::spawn(move || ways.hand_on(&listener)))
        };
        let threads = listeners.into_iter().flatten().map(start).collect();
        SlowPort {
            port,
            ways,
            threads,
        }
    }

    /// The next connection's handshake waits.
    fn slow_one(&self) {
        self.ways.slow.store(1, Ordering::SeqCst);
    }
}

impl Drop for SlowPort {
    fn drop(&mut self) {
        self.ways.is_over.store(true, Ordering::SeqCst);
        for (address, thread) in self.threads.drain(..) {
            // Wakes it from its wait for a connection.
            drop(TcpStream::connect(address));
            let _ = thread.join();
        }
    }
}

impl Ways {
    fn is_over(&self) -> bool {
        self.is_over.load(Ordering::SeqCst)
    }

    /// Hands what `listener` takes on to the server, until the port closes; then waits for its
    /// connections' threads.
    fn hand_on(&self, listener: &TcpListener) {
        thread::scope(|scope| {
            for client in listener.incoming().map_while(Result::ok) {
                if self.is_over() {
                    return;
                }
                let left = |n: u64| n.checked_sub(1);
                let slow = self
                    .slow
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, left);
                scope.spawn(move || {
                    if slow.is_ok() {
                        thread::sleep(DELAY);
                    }
                    if !self.is_over() {
                        self.join(&client);
                    }
                });
            }
        });
    }

    /// Hands on both ways between `client` and a connection to the server.
    fn join(&self, client: &TcpStream) {
        let Ok(server) = TcpStream::connect(("127.0.0.1", self.server)) else {
            return;
        };
        thread::scope(|scope| {
            scope.spawn(|| self.pass(&server, client));
            self.pass(client, &server);
        });
    }

    /// Hands on what comes from `from` until one of the two ends or the port closes.
    fn pass(&self, mut from: &TcpStream, mut to: &TcpStream) {
        from.set_read_timeout(Some(LOOK)).expect("a time over 0");
        let mut buffer = [0; 16 * 1024];
        loop {
            match from.read(&mut buffer) {
                Ok(len @ 1..) => {
                    if to.write_all(&buffer[..len]).is_err() {
                        break;
                    }
                }
                Err(error) if is_a_look(error.kind()) && !self.is_over() => {}
                _ => break,
            }
        }
        let _ = to.shutdown(Shutdown::Write);
    }
}

/// How a read ends that only ran out of its time, by the system.
fn is_a_look(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

/// This Windows' build, from `ver`: "Microsoft Windows [Version 10.0.19042.1889]".
fn build() -> u32 {
    let said = Command::new("cmd").args(["/c", "ver"]).output();
    let said = String::from_utf8_lossy(&said.expect("cmd runs").stdout).into_owned();
    let build = said.split('.').nth(2).and_then(|build| build.parse().ok());
    build.unwrap_or_else(|| panic!("no build in {said:?}"))
}

/// Sends `wire`, whose connection is slow, and gives it up before that connection is there.
fn give_up(half: &Arc<HttpsHalf>, wire: Wire, is_cancelled: bool) {
    const CALL: u64 = 1_000_000;
    if is_cancelled {
        let running = Running::send(half, CALL, &wire);
        thread::sleep(Duration::from_millis(100));
        running.cancel(half);
        let answer = running.finished();
        assert!(answer.is_none(), "a cancelled call says nothing");
    } else {
        let wire = wire.connect_timeout_ms(100);
        assert_eq!(Running::send(half, CALL, &wire).code(), TIMEOUT);
    }
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_write_after_one_that_ended_while_it_connected_goes_out() {
    const ROUNDS: usize = 12;
    let _watch = Watch::over("a_write_after_one_that_ended_while_it_connected_goes_out");
    let server = server();
    server.trust();
    let slow = SlowPort::to(server.port);
    let port = slow.port;
    let half = HttpsHalf::new(&[&format!("localhost:{port}")], 2).expect("an entry");
    let half = Arc::new(half);
    // The server's own port has no place in this half, so the log comes through the slow one.
    assert_eq!(status(&half, &Wire::get(port, "/ok")), Some(200));
    let shares_connections = build() < FIRST_WITH_OWN_POOLS;
    let (mut sent, mut times) = (BTreeMap::new(), [Vec::new(), Vec::new()]);
    for round in 0..ROUNDS {
        slow.slow_one();
        let (_, wire) = write(port, "/ok", 4 * (round % 2));
        give_up(&half, wire, round % 4 < 2);
        // Before, about when and after the connection would have been there.
        thread::sleep(Duration::from_millis([0, 250, 500][round / 4 % 3]));
        for (at, body) in [0, 4].into_iter().enumerate() {
            let (target, wire) = write(port, "/ok", body);
            let start = Instant::now();
            let answer = send(&half, &target, &wire);
            times[at].push(start.elapsed());
            if !shares_connections {
                assert_eq!(answer, Some(200), "refused in round {round}: {target}");
            }
            sent.insert(target, answer.is_some());
        }
    }
    let [first, second] = times.map(median);
    println!("median: the write after one given up {first:?}, the next one {second:?}");
    let seen = arrived(port, &half);
    let counts = count(&sent, &seen);
    println!("writes after {ROUNDS} that were given up: {counts:?}");
    assert!(counts.twice.is_empty(), "sent twice: {:?}", counts.twice);
    // The writes that were given up too.
    let writes = seen.iter().filter(|one| one.method != "GET");
    let on_kept = writes.filter(|one| one.index > 0).count();
    assert_eq!(on_kept, 0, "writes on a kept connection");
    // One that was given up leaves one connection at most.
    assert!(
        counts.unanswered <= ROUNDS,
        "refused in {} writes",
        counts.unanswered
    );
}
