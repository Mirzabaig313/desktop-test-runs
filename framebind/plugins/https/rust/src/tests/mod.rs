use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_core::BuildCx;
use framebind_core::plugin::{Payload, PluginError, Writer};
use framebind_test::TestApp;
use framebind_test::free_spy::FreeSpy;
use zeroize::Zeroizing;

use crate::config::CheckedConfig;
use crate::{CHANNEL, ConfigError, Https, HttpsConfig, Method, Request, RequestFault, wire};

mod channel;
mod client;
mod config;
mod decode;
mod errors;
mod logging;
mod platform;
mod request;
mod vectors;

// Counts the blocks freed while they still hold a marker text, so a test can see that a reply's
// bytes are wiped before their block is freed. It passes every call to the system allocator.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// A timeout no test reaches: the calls end by their answer or a refusal.
const LONG: Duration = Duration::from_secs(30);

/// An app with a bare root.
fn app() -> TestApp {
    TestApp::new(|| |cx: &mut BuildCx| cx.element())
}

/// A configuration that allows `hosts`, with the default limits.
fn allowing(hosts: &[&str]) -> HttpsConfig {
    HttpsConfig {
        allowed_hosts: hosts.iter().map(|host| (*host).to_owned()).collect(),
        ..HttpsConfig::default()
    }
}

/// `Https::new(config)`, inside the runtime of `app`.
fn make_in(app: &mut TestApp, config: HttpsConfig) -> Result<Https, ConfigError> {
    app.update(|| Https::new(config))
}

/// `Https::new(config)`, inside the runtime of a new app.
fn make(config: HttpsConfig) -> Result<Https, ConfigError> {
    make_in(&mut app(), config)
}

/// The checked (host, port) pairs of a configuration that must be accepted.
fn pairs(config: HttpsConfig) -> Vec<(String, u16)> {
    let https = make(config).expect("an accepted configuration");
    https
        .config
        .hosts
        .iter()
        .map(|allowed| (allowed.host.clone(), allowed.port))
        .collect()
}

/// The checked form of a configuration that must be accepted; no runtime is needed.
fn checked(config: HttpsConfig) -> CheckedConfig {
    crate::config::check(config).expect("an accepted configuration")
}

/// The default limits with `api.example.com` and `api.example.com:8443` allowed: the
/// configuration of the wire vectors.
fn vector_config() -> CheckedConfig {
    checked(allowing(&["api.example.com", "api.example.com:8443"]))
}

/// A request to `url` with no header and no body.
fn request_to(method: Method, url: &str) -> Request {
    Request::new(method, Zeroizing::new(url.to_owned()))
}

/// `request` checked against `config` and, only when it passes, encoded: a refused request
/// yields its fault and no bytes.
fn encoded(request: &Request, config: &CheckedConfig) -> Result<Vec<u8>, RequestFault> {
    crate::request::check(request, config).map(|checked| wire::encode(&checked).finish())
}

/// `reply` as a platform half's answer to a `SEND` on the plugin's channel: the `Payload` the
/// call returns, which holds `reply`'s own buffer (same address and capacity). The app and the
/// fake native side are gone when it returns, so they free nothing later.
fn delivered(reply: Vec<u8>) -> Payload {
    let mut app = app();
    let answer = Mutex::new(Some(reply));
    app.install_native(move |native| {
        native.answer(CHANNEL.name(), move |_, _| {
            let mut answer = answer.lock().unwrap_or_else(PoisonError::into_inner);
            answer.take().ok_or(PluginError::BadMessage)
        });
    });
    let channel = app.update(|| CHANNEL.blocking());
    // A blocking call on the UI thread trips a debug assertion.
    thread::spawn(move || channel.call(wire::SEND, Vec::new(), LONG))
        .join()
        .expect("the caller returns")
        .expect("the fake native side answers")
}

/// A reply with status 200, the kept values `values` and `body`, written field by field.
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
    // No spare room: every byte of the block is one this test wrote, so a wipe test sees only
    // the reply's own bytes.
    reply.shrink_to_fit();
    reply
}
