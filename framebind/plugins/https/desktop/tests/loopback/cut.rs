//! Whole bodies, and bodies that end early: a cut one is never the answer. One test for each way
//! a body says how long it is, so a client that does not notice one of them is named.

use super::anchored::trusting;
use super::call::Running;
use super::server::Server;
use super::wire::Wire;

const IO: i32 = 4;

/// The code a `GET` of `path` ends with, after a whole answer from the same server.
fn code_of(path: &str) -> i32 {
    let server = Server::run("raw", &[]);
    let half = trusting(&server);
    let get = |path: &str| Running::send(&half, 1, &Wire::get(server.port, path));
    assert_eq!(get("/empty").reply().status, 200);
    get(path).code()
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn whole_bodies_come_whole() {
    let server = Server::run("raw", &[]);
    let half = trusting(&server);
    for (path, body) in [("/chunked", "whole"), ("/gzip", "{}"), ("/open", "whole")] {
        // The packed body of `/gzip` is longer than the unpacked one.
        let reply = Running::send(&half, 1, &Wire::get(server.port, path)).reply();
        assert_eq!(reply.body, body.as_bytes(), "{path}");
    }
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_body_under_its_length_is_an_error() {
    assert_eq!(code_of("/short"), IO);
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_body_with_no_last_chunk_is_an_error() {
    assert_eq!(code_of("/chunked-short"), IO);
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_cut_gzip_body_is_an_error() {
    assert_eq!(code_of("/gzip-short"), IO);
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_cut_body_in_an_unknown_coding_is_an_error() {
    assert_eq!(code_of("/br-short"), IO);
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_connection_cut_under_an_open_body_is_an_error() {
    assert_eq!(code_of("/open-short"), IO);
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_flood_of_headers_is_an_error() {
    assert_eq!(code_of("/flood"), IO);
}
