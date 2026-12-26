//! The case that needs no test-only trust, the same for every half: a default build trusts no extra
//! certificate.

use std::sync::Arc;

use framebind_core::plugin::PlatformHalf;

use super::call::Running;
use super::server::Server;
use super::wire::Wire;
use super::{DEFAULT_CONCURRENCY, HttpsHalf, TLS};

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn a_self_signed_server_without_the_anchor_answers_tls() {
    let server = Server::start();
    let half = HttpsHalf::new(&[&server.host_port()], DEFAULT_CONCURRENCY)
        .expect("the server's entry passes the grammar");
    let half = Arc::new(half);
    let call = Running::send(&half, 1, &Wire::get(server.port, "/hello"));
    assert_eq!(call.code(), TLS);
    half.close();
}
