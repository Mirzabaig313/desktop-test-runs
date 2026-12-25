//! What the process's environment changes, each case in a child process with its own: the test
//! binary run again for the one test, with the variables set before anything starts.

use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use framebind_core::plugin::PlatformHalf;
use framebind_plugin_https_desktop::HttpsHalf;

use super::LONG;
use super::call::Running;
use super::server::Folder;
use super::wire::Wire;

/// Set in the child: what the parent hands it.
const CHILD: &str = "FRAMEBIND_LOOPBACK_CHILD";

/// Runs the test `name` again in a child with `value` and the variables `set`.
fn run_child(name: &str, value: &str, set: &[(&str, &str)]) {
    let test = std::env::current_exe().expect("this test binary");
    let output = Command::new(test)
        .args(["--exact", name, "--ignored", "--nocapture"])
        .env(CHILD, value)
        .envs(set.iter().copied())
        .output()
        .expect("the child runs");
    let text = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}{errors}");
    assert!(text.contains("1 passed"), "the child ran the test: {text}");
}

#[test]
#[ignore = "runs a child process"]
fn the_key_log_variable_refuses_every_call_and_loads_nothing() {
    const NAME: &str = "environment::the_key_log_variable_refuses_every_call_and_loads_nothing";
    if std::env::var_os(CHILD).is_none() {
        let folder = Folder::new();
        let file = folder.path().join("keys");
        let path = file.to_str().expect("UTF-8");
        run_child(NAME, "", &[("SSLKEYLOGFILE", path)]);
        assert!(!file.exists(), "no key was written");
        return run_child(NAME, "", &[("SSLKEYLOGFILE", "")]);
    }
    let half = Arc::new(HttpsHalf::new(&["localhost:1"], 1).expect("an entry"));
    for id in 1..3 {
        assert_eq!(Running::send(&half, id, &Wire::get(1, "/")).code(), 7);
    }
    let maps = std::fs::read_to_string("/proc/self/maps").expect("the process's files");
    assert!(maps.contains("libc.so"), "the list names the libraries");
    assert!(!maps.contains("libcurl"), "libcurl is not loaded");
}

/// A `getaddrinfo` that says it was called, in the file the environment names, and fails after
/// 3 s.
const STALLED_LOOKUP: &str = r#"
#include <fcntl.h>
#include <netdb.h>
#include <stdlib.h>
#include <unistd.h>
int getaddrinfo(const char *n, const char *s, const struct addrinfo *h, struct addrinfo **r) {
  (void)n; (void)s; (void)h; (void)r;
  close(open(getenv("FRAMEBIND_LOOKUP"), O_CREAT | O_WRONLY, 0600));
  sleep(3);
  return EAI_AGAIN;
}
"#;

#[test]
#[ignore = "runs a child process, and needs the C compiler Rust links with (cc)"]
fn a_cancel_and_a_close_do_not_wait_for_a_stalled_lookup() {
    const NAME: &str = "environment::a_cancel_and_a_close_do_not_wait_for_a_stalled_lookup";
    let Some(seen) = std::env::var_os("FRAMEBIND_LOOKUP") else {
        let folder = Folder::new();
        let path = |name: &str| folder.path().join(name).display().to_string();
        std::fs::write(path("stall.c"), STALLED_LOOKUP).expect("the source");
        let built = Command::new("cc")
            .args([
                "-shared",
                "-fPIC",
                "-o",
                &path("stall.so"),
                &path("stall.c"),
            ])
            .status();
        assert!(built.expect("cc runs").success());
        let set = [
            ("LD_PRELOAD", path("stall.so")),
            ("FRAMEBIND_LOOKUP", path("seen")),
        ];
        let set = set.each_ref().map(|(name, value)| (*name, value.as_str()));
        return run_child(NAME, "", &set);
    };
    let half = Arc::new(HttpsHalf::new(&["stalled.invalid"], 1).expect("an entry"));
    let wire = Wire::get(443, "/")
        .at_host("stalled.invalid")
        .deadline_ms(300);
    let start = Instant::now();
    let call = Running::send(&half, 1, &wire);
    while !std::path::Path::new(&seen).exists() {
        assert!(start.elapsed() < LONG, "the lookup runs");
        std::thread::yield_now();
    }
    let hooks = Instant::now();
    half.cancel(2);
    half.close();
    assert!(
        hooks.elapsed() < Duration::from_secs(1),
        "the hooks only signal"
    );
    // The answer of a closed half, which a host drops.
    assert_eq!(call.code(), 4);
    // Below 8.20.0 libcurl waits for its lookup thread; from there on it does not.
    println!("the call ended after {} ms", start.elapsed().as_millis());
}

#[cfg(feature = "lab-anchor")]
mod anchored {
    use std::fs;

    use super::super::server::Server;
    use super::*;

    /// A half for the server whose port and certificate file `CHILD` names.
    fn half_of_parent() -> (Arc<HttpsHalf>, u16) {
        let value = std::env::var(CHILD).expect("set by the parent");
        let (port, file) = value.split_once(' ').expect("a port and a file");
        let der = Vec::leak(fs::read(file).expect("the certificate"));
        let port: u16 = port.parse().expect("a port");
        let server = format!("localhost:{port}");
        let half = HttpsHalf::new(&[&server, "localhost:1"], 1)
            .expect("two entries")
            .with_lab_anchor(&server, der);
        (Arc::new(half), port)
    }

    /// The server's port and its certificate, written in `folder`, for [`half_of_parent`].
    fn hand_over(server: &Server, folder: &Folder) -> String {
        let file = folder.path().join("anchor.der");
        fs::write(&file, &server.der).expect("the certificate");
        format!("{} {}", server.port, file.display())
    }

    #[test]
    #[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
    fn a_proxy_sees_no_header_and_answers_for_no_server() {
        const NAME: &str =
            "environment::anchored::a_proxy_sees_no_header_and_answers_for_no_server";
        if std::env::var_os(CHILD).is_none() {
            let (server, proxy) = (Server::start(), Server::run("proxy", &[]));
            let folder = Folder::new();
            let address = format!("http://127.0.0.1:{}", proxy.port);
            run_child(
                NAME,
                &hand_over(&server, &folder),
                &[("https_proxy", &address)],
            );
            let head = proxy.next_line();
            assert!(head.contains("CONNECT localhost:"), "{head}");
            for hidden in ["loopback-token", "uthorization", "/echo"] {
                assert!(!head.contains(hidden), "{head}");
            }
            return;
        }
        let (half, port) = half_of_parent();
        let wire = Wire::post(port, "/echo", b"body".to_vec())
            .header("Authorization", b"Bearer loopback-token")
            .keep("X-Auth")
            .keep("X-Proxy");
        let reply = Running::send(&half, 1, &wire).reply();
        assert_eq!((reply.status, reply.body.as_slice()), (200, &b"body"[..]));
        let auth = Some("Bearer loopback-token".to_owned());
        assert_eq!(
            reply.kept,
            [auth, None],
            "the proxy's header is not the server's"
        );
        // The proxy refuses the tunnel with a 407 and a body.
        let refused = Running::send(&half, 2, &Wire::get(1, "/").keep("X-Kept"));
        assert_eq!(refused.code(), 4);
    }

    #[test]
    #[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
    fn a_servers_407_is_the_answer_though_the_proxy_has_a_password() {
        const NAME: &str =
            "environment::anchored::a_servers_407_is_the_answer_though_the_proxy_has_a_password";
        if std::env::var_os(CHILD).is_none() {
            let (server, proxy) = (Server::start(), Server::run("proxy", &[]));
            let folder = Folder::new();
            let address = format!("http://name:secret@127.0.0.1:{}", proxy.port);
            run_child(
                NAME,
                &hand_over(&server, &folder),
                &[("https_proxy", &address)],
            );
            assert!(proxy.next_line().contains("Proxy-Authorization: Basic"));
            return;
        }
        let (half, port) = half_of_parent();
        let wire = Wire::post(port, "/407", b"body".to_vec());
        let reply = Running::send(&half, 1, &wire).reply();
        assert_eq!((reply.status, reply.body.as_slice()), (407, &b"denied"[..]));
        let count = Running::send(&half, 2, &Wire::get(port, "/count?path=/407")).reply();
        assert_eq!(count.body, b"1", "the server got it once");
    }

    #[test]
    #[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
    fn a_proxy_over_tls_with_an_untrusted_certificate_answers_tls() {
        const NAME: &str =
            "environment::anchored::a_proxy_over_tls_with_an_untrusted_certificate_answers_tls";
        if std::env::var_os(CHILD).is_none() {
            let (server, proxy) = (Server::start(), Server::run("tls-proxy", &[]));
            let folder = Folder::new();
            let address = format!("https://localhost:{}", proxy.port);
            return run_child(
                NAME,
                &hand_over(&server, &folder),
                &[("https_proxy", &address)],
            );
        }
        let (half, port) = half_of_parent();
        let call = Running::send(&half, 1, &Wire::get(port, "/hello"));
        assert_eq!(call.code(), 3);
    }

    #[test]
    #[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
    fn a_netrc_file_is_not_read() {
        const NAME: &str = "environment::anchored::a_netrc_file_is_not_read";
        if std::env::var_os(CHILD).is_none() {
            let (server, folder) = (Server::start(), Folder::new());
            let netrc = "machine localhost login name password secret\n";
            fs::write(folder.path().join(".netrc"), netrc).expect("the file");
            let home = folder.path().to_str().expect("UTF-8");
            let set = [("HOME", home), ("NETRC", &format!("{home}/.netrc"))];
            return run_child(NAME, &hand_over(&server, &folder), &set);
        }
        let (half, port) = half_of_parent();
        let reply = Running::send(&half, 1, &Wire::get(port, "/headers")).reply();
        let sent = String::from_utf8(reply.body).expect("JSON");
        assert!(
            sent.contains("host") && !sent.contains("authorization"),
            "{sent}"
        );
    }
}
