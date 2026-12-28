//! The HTTPS card: one `GET` through the HTTPS plugin to the measure server
//! ([`crate::MEASURE_HOST`]).
//!
//! Only a build made with that server's certificate allows the host. In any other build the plugin
//! refuses the request, and the card says so. The card shows fixed texts, a status and a byte
//! count, never a host, a path or a body.

pub(crate) mod lab;

use framebind_core::plugin::CancelToken;
use framebind_core::{LiveRegion, View, signal};
use framebind_plugin_https::{Https, HttpsConfig, HttpsError, Method, Request};
use framebind_widgets::{SPACE, button, card, text};
use zeroize::Zeroizing;

use super::{Calls, WAITING};
use crate::card_header;

pub(crate) const NOT_SENT: &str = "not sent yet";
/// The plugin does not accept the host's name.
pub(crate) const BAD_HOST: &str = "the measure server's host is not valid";
pub(crate) const NOT_STARTED: &str = "the request could not start";
/// DNS failed, the host refused the connection, or there is no route to it.
pub(crate) const NO_CONNECTION: &str = "no connection";
/// The time to connect or the whole deadline ran out.
pub(crate) const TIMED_OUT: &str = "no answer in time";
/// The TLS handshake failed, or the platform is set up to store responses.
pub(crate) const NOT_SECURE: &str = "the secure connection failed";
/// A check refused the request before it was sent.
pub(crate) const REFUSED: &str = "the request was refused";
pub(crate) const TOO_LARGE: &str = "the answer is too large";
pub(crate) const FAILED: &str = "the request failed";

/// The measure server's two replies. 32 MiB is the largest body the plugin takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Size {
    Small,
    Large,
}

impl Size {
    pub(crate) const ALL: [Size; 2] = [Size::Small, Size::Large];

    fn path(self) -> &'static str {
        match self {
            Size::Small => "/1mib",
            Size::Large => "/32mib",
        }
    }

    /// The size in a run's line, which `compare.sh` reads.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Size::Small => "1mib",
            Size::Large => "32mib",
        }
    }

    /// The label of the run's button, which `compare.sh` taps.
    pub(crate) fn button(self) -> &'static str {
        match self {
            Size::Small => "Run 1 MiB",
            Size::Large => "Run 32 MiB",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    Connect,
    Timeout,
    Tls,
    Refused,
    TooLarge,
    Other,
}

impl Failure {
    fn of(error: HttpsError) -> Failure {
        match error {
            HttpsError::Connect => Failure::Connect,
            HttpsError::Timeout => Failure::Timeout,
            HttpsError::Tls | HttpsError::PlatformStores => Failure::Tls,
            HttpsError::Refused(_) => Failure::Refused,
            HttpsError::TooLarge => Failure::TooLarge,
            _ => Failure::Other,
        }
    }

    fn line(self) -> &'static str {
        match self {
            Failure::Connect => NO_CONNECTION,
            Failure::Timeout => TIMED_OUT,
            Failure::Tls => NOT_SECURE,
            Failure::Refused => REFUSED,
            Failure::TooLarge => TOO_LARGE,
            Failure::Other => FAILED,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Failure::Connect => "connect",
            Failure::Timeout => "timeout",
            Failure::Tls => "tls",
            Failure::Refused => "refused",
            Failure::TooLarge => "too-large",
            Failure::Other => "other",
        }
    }
}

/// The plugin's client with `host` as its one allowed host. `None` when the plugin refuses the
/// name. UI thread only.
pub(crate) fn client(host: &str) -> Option<Https> {
    Https::new(HttpsConfig {
        allowed_hosts: vec![host.to_owned()],
        ..HttpsConfig::default()
    })
    .ok()
}

fn get(host: &str, size: Size) -> Request {
    let url = Zeroizing::new(format!("https://{host}{}", size.path()));
    Request::new(Method::Get, url)
}

pub(crate) fn https_card(host: &'static str) -> impl View {
    let line = signal(NOT_SENT.to_owned());
    let calls = Calls::scoped();
    let send = move || {
        let Some(https) = client(host) else {
            line.set(BAD_HOST.to_owned());
            return;
        };
        line.set(WAITING.to_owned());
        let work = move |token: CancelToken| {
            match https.send(get(host, Size::Small), &token) {
                Ok(response) => Some(format!(
                    "Status {}, {} bytes",
                    response.status(),
                    response.body().len()
                )),
                // A newer tap or the end of the page cancelled it.
                Err(HttpsError::Cancelled) => None,
                Err(error) => Some(Failure::of(error).line().to_owned()),
            }
        };
        let done = move |shown: Option<String>| {
            if let Some(shown) = shown {
                line.set(shown);
            }
        };
        if !calls.spawn_newest(work, done) {
            line.set(NOT_STARTED.to_owned());
        }
    };
    card((
        card_header("HTTPS", "measure server"),
        button("Send request").on_tap(send),
        text(move || line.get())
            .name("HTTPS")
            .live(LiveRegion::Polite),
    ))
    .gap(SPACE.s)
}
