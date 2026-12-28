use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use framebind_core::plugin::{Payload, TestNative, Writer};
use framebind_test::TestApp;
use framebind_test::free_spy::FreeSpy;
use framebind_test::plugin;
use zeroize::Zeroizing;

use crate::config::CheckedConfig;
use crate::{CHANNEL, ConfigError, Https, HttpsConfig, Method, Request, RequestError, wire};

/// Fails to compile when one of these stops being `Send` and `Sync`.
const _: () = {
    const fn crosses_threads<T: Send + Sync>() {}
    crosses_threads::<Https>();
    crosses_threads::<HttpsConfig>();
    crosses_threads::<Request>();
    crosses_threads::<crate::Response>();
    crosses_threads::<crate::HttpsError>();
    crosses_threads::<ConfigError>();
};

mod channel;
mod client;
mod config;
mod decode;
mod errors;
mod image;
mod logging;
mod platform;
mod request;
mod running;
mod task;
mod vectors;

// Counts the blocks freed while they still hold a marker text, so a test can see that a reply's
// bytes were wiped first.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

const HANG_GUARD: Duration = Duration::from_secs(10);

fn allowing(hosts: &[&str]) -> HttpsConfig {
    HttpsConfig {
        allowed_hosts: hosts.iter().map(|host| (*host).to_owned()).collect(),
        ..HttpsConfig::default()
    }
}

fn make_in(app: &mut TestApp, config: HttpsConfig) -> Result<Https, ConfigError> {
    app.update(|| Https::new(config))
}

fn make(config: HttpsConfig) -> Result<Https, ConfigError> {
    make_in(&mut TestApp::bare(), config)
}

fn client_with(
    config: HttpsConfig,
    set_answers: impl FnOnce(&TestNative),
) -> (TestApp, Arc<TestNative>, Https) {
    let mut app = TestApp::bare();
    let native = app.install_native(set_answers);
    let https = make_in(&mut app, config).expect("accepted");
    (app, native, https)
}

/// A platform half that answers nothing. The receiver gets one message per message it gets.
fn announcing_client(config: HttpsConfig) -> (TestApp, Arc<TestNative>, Https, Receiver<()>) {
    let mut app = TestApp::bare();
    let (native, announced) = app.install_announcing_native(|_| {});
    let https = make_in(&mut app, config).expect("accepted");
    (app, native, https, announced)
}

fn pairs(config: HttpsConfig) -> Vec<(String, u16)> {
    let https = make(config).expect("an accepted configuration");
    https
        .config
        .hosts
        .iter()
        .map(|allowed| (allowed.host.clone(), allowed.port))
        .collect()
}

fn checked(config: HttpsConfig) -> CheckedConfig {
    crate::config::check(config).expect("an accepted configuration")
}

/// The configuration of the wire vectors.
fn vector_config() -> CheckedConfig {
    checked(allowing(&["api.example.com", "api.example.com:8443"]))
}

fn request_to(method: Method, url: &str) -> Request {
    Request::new(method, Zeroizing::new(url.to_owned()))
}

/// The encoded request, or the fault of a refused one.
fn encoded(request: &Request, config: &CheckedConfig) -> Result<Vec<u8>, RequestError> {
    crate::request::check(request, config).map(|checked| wire::encode(&checked).finish())
}

/// The `Payload` a call returns for `reply`, in `reply`'s own buffer. The app and the fake half are
/// gone when this returns, so they free nothing later.
fn delivered(reply: Vec<u8>) -> Payload {
    plugin::delivered(CHANNEL, wire::SEND, reply)
}

pub(super) fn reply_with(values: &[Option<&str>], body: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1).u32(200);
    w.list_len(u32::try_from(values.len()).expect("a few values"));
    for value in values {
        match value {
            None => w.none(),
            Some(value) => w.some().str(value),
        };
    }
    w.bytes(body);
    let mut reply = w.finish();
    // No spare room, so that a wipe test sees only the reply's own bytes.
    reply.shrink_to_fit();
    reply
}
