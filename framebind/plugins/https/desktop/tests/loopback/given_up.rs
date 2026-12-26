//! A write that ends while its connection is being made leaves nothing that the next write is
//! wrongly refused for: a connection WinHTTP finishes on its own and gives to the next one would be
//! new to nobody and reported to nobody.

use std::io::{Read, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use framebind_plugin_https_desktop::HttpsHalf;

use super::TIMEOUT;
use super::call::Running;
use super::once::{Watch, arrived, send, server, status, write};
use super::wire::Wire;

/// How long the slow port keeps a connection before its first byte goes on.
const DELAY: Duration = Duration::from_millis(300);

/// A port that leads to the server at `port`, whose handshakes wait [`DELAY`] while `slow` is not
/// 0; each slow connection takes one from it.
fn slow_port(port: u16, slow: &Arc<AtomicU64>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let own = listener.local_addr().expect("bound").port();
    // `localhost` names this one first, and a closed port of it takes time on an older Windows.
    if let Ok(listener) = TcpListener::bind(("::1", own)) {
        hand_on(listener, port, slow);
    }
    hand_on(listener, port, slow);
    own
}

/// Hands what `listener` takes on to the server at `port`, as [`slow_port`] says.
fn hand_on(listener: TcpListener, port: u16, slow: &Arc<AtomicU64>) {
    let slow = Arc::clone(slow);
    std::thread::spawn(move || {
        for client in listener.incoming().map_while(Result::ok) {
            let left = |n: u64| n.checked_sub(1);
            let is_slow = slow.try_update(Ordering::SeqCst, Ordering::SeqCst, left);
            std::thread::spawn(move || {
                if is_slow.is_ok() {
                    std::thread::sleep(DELAY);
                }
                let server = TcpStream::connect(("127.0.0.1", port)).expect("the server");
                let (from, to) = (client.try_clone(), server.try_clone());
                std::thread::spawn(move || pass(server, from.expect("a socket")));
                pass(client, to.expect("a socket"));
            });
        }
    });
}

/// Hands on what comes from `from` until one of the two ends.
fn pass(mut from: TcpStream, mut to: TcpStream) {
    let mut buffer = [0; 16 * 1024];
    while let Ok(len @ 1..) = from.read(&mut buffer) {
        if to.write_all(&buffer[..len]).is_err() {
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Write);
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_write_after_one_that_ended_while_it_connected_goes_out() {
    let _watch = Watch::over("a_write_after_one_that_ended_while_it_connected_goes_out");
    let server = server();
    server.trust();
    let slow = Arc::new(AtomicU64::new(0));
    let port = slow_port(server.port, &slow);
    let half = HttpsHalf::new(&[&format!("localhost:{port}")], 2).expect("an entry");
    let half = Arc::new(half);
    // The server's own port has no place in this half, so the log comes through the slow one.
    assert_eq!(status(&half, &Wire::get(port, "/ok")), Some(200));
    for round in 0..12 {
        slow.store(1, Ordering::SeqCst);
        let (_, wire) = write(port, "/ok", 4 * (round % 2));
        let is_cancelled = round % 4 < 2;
        if is_cancelled {
            let running = Running::send(&half, 1_000_000, &wire);
            std::thread::sleep(Duration::from_millis(100));
            running.cancel(&half);
            assert!(
                running.finished().is_none(),
                "a cancelled call says nothing"
            );
        } else {
            let wire = wire.connect_timeout_ms(100);
            assert_eq!(Running::send(&half, 1_000_000, &wire).code(), TIMEOUT);
        }
        // Before, about when and after the connection would have been there.
        let wait = [0, 250, 500][round / 4 % 3];
        std::thread::sleep(Duration::from_millis(wait));
        for body in [0, 4] {
            let (target, wire) = write(port, "/ok", body);
            let answer = send(&half, &target, &wire);
            assert_eq!(answer, Some(200), "refused in round {round}: {target}");
        }
    }
    let seen = arrived(port, &half);
    let writes = seen.iter().filter(|one| one.method != "GET");
    let on_kept = writes.filter(|one| one.index > 0).count();
    assert_eq!(on_kept, 0, "writes on a kept connection");
}
