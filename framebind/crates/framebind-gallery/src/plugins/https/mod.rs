//! The HTTPS card of the Plugins page: the HTTPS plugin (`framebind-plugin-https`, channel
//! `framebind.https`) sending one `GET` to the measure server of the plugin's native comparison,
//! and, in `lab`, the screen the lab property's `open=https` starts on, which holds this card and
//! the measure's runs.
//!
//! The card sends to the gallery's measure server ([`crate::MEASURE_HOST`]) on every start.
//! Only a measure build (one given the measure server's certificate) lets the plugin's platform
//! half allow that host; in any other build the platform half refuses the request, and the card
//! shows the refused line, which is the allowed-host rule at work.
//!
//! A request runs on a pool thread ([`spawn`]) with a cancel token of its own; its line reaches
//! the card on the UI thread. A second tap cancels the call before it, and leaving the screen
//! cancels the call in flight. Every line is fixed text, a status or a byte count: no host, path
//! or body shows, and nothing is logged. The card asks for no frame at rest.

pub(crate) mod lab;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::plugin::CancelToken;
use framebind_core::{LiveRegion, View, on_cleanup, signal, spawn};
use framebind_plugin_https::{Https, HttpsConfig, HttpsError, Method, Request};
use framebind_widgets::{SPACE, button, card};
use zeroize::Zeroizing;

use super::{WAITING, result_line};
use crate::card_header;

/// The card's line before the first tap.
pub(crate) const NOT_SENT: &str = "not sent yet";
/// The host the lab start gave is not one the plugin accepts.
pub(crate) const BAD_HOST: &str = "the measure server's host is not valid";
/// No pool thread took the request.
pub(crate) const NOT_STARTED: &str = "the request could not start";
/// DNS failed, the host refused the connection, or no route led to it.
pub(crate) const NO_CONNECTION: &str = "no connection";
/// The connect bound or the deadline ran out.
pub(crate) const TIMED_OUT: &str = "no answer in time";
/// The TLS handshake failed, or the platform is set up to store responses.
pub(crate) const NOT_SECURE: &str = "the secure connection failed";
/// A check refused the request before it was sent: on a build without the measure server's
/// certificate, the platform half allows no host.
pub(crate) const REFUSED: &str = "the request was refused";
/// The answer's body is over the cap.
pub(crate) const TOO_LARGE: &str = "the answer is too large";
/// Any other failure.
pub(crate) const FAILED: &str = "the request failed";

/// The measure server's two replies: 1 MiB and 32 MiB, the largest body the plugin takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Size {
    Small,
    Large,
}

impl Size {
    pub(crate) const ALL: [Size; 2] = [Size::Small, Size::Large];

    /// The path the measure server answers with this reply.
    fn path(self) -> &'static str {
        match self {
            Size::Small => "/1mib",
            Size::Large => "/32mib",
        }
    }

    /// The size's word in a run line, which `compare.sh` reads.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Size::Small => "1mib",
            Size::Large => "32mib",
        }
    }

    /// The label of the button that runs this size, which `compare.sh` taps.
    pub(crate) fn button(self) -> &'static str {
        match self {
            Size::Small => "Run 1 MiB",
            Size::Large => "Run 32 MiB",
        }
    }
}

/// How a request failed, as the lines name it.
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

    /// The card's fixed line.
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

    /// The word of a failed run line.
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

/// UI thread, inside the runtime: the plugin's client for `host`, its one allowed host, with
/// the default limits; `None` when the plugin refuses the host.
fn client(host: &str) -> Option<Https> {
    Https::new(HttpsConfig {
        allowed_hosts: vec![host.to_owned()],
        ..HttpsConfig::default()
    })
    .ok()
}

/// A `GET` of the measure server's reply `size` on `host`.
fn get(host: &str, size: Size) -> Request {
    let url = Zeroizing::new(format!("https://{host}{}", size.path()));
    Request::new(Method::Get, url)
}

/// The call in flight of one button: its token, which the next start and the end of the scope
/// cancel, and a count of starts, so the value of a call a newer one replaced is not shown.
struct Calls {
    token: RefCell<Option<CancelToken>>,
    started: Cell<u32>,
}

impl Calls {
    /// Calls whose token is cancelled when the current scope ends.
    fn scoped() -> Rc<Calls> {
        let calls = Rc::new(Calls {
            token: RefCell::new(None),
            started: Cell::new(0),
        });
        let ending = Rc::clone(&calls);
        on_cleanup(move || ending.cancel());
        calls
    }

    /// Cancels the call before, and gives the new call's token and number.
    fn start(&self) -> (CancelToken, u32) {
        self.cancel();
        let token = CancelToken::new();
        *self.token.borrow_mut() = Some(token.clone());
        let number = self.started.get().wrapping_add(1);
        self.started.set(number);
        (token, number)
    }

    /// Whether call `number` is the newest.
    fn is_newest(&self, number: u32) -> bool {
        self.started.get() == number
    }

    fn cancel(&self) {
        let token = self.token.borrow_mut().take();
        if let Some(token) = token {
            token.cancel();
        }
    }
}

/// The card: "Send request" sends one `GET` of the small reply to `host`, and the line shows
/// the status and the body's length, or a fixed line. It sends nothing before the tap.
pub(crate) fn https_card(host: &'static str) -> impl View {
    let line = signal(NOT_SENT.to_owned());
    let calls = Calls::scoped();
    let send = move || {
        let Some(https) = client(host) else {
            line.set(BAD_HOST.to_owned());
            return;
        };
        let (token, number) = calls.start();
        line.set(WAITING.to_owned());
        let calls = Rc::clone(&calls);
        let work = move || {
            match https.send(get(host, Size::Small), &token) {
                Ok(response) => Some(format!(
                    "Status {}, {} bytes",
                    response.status(),
                    response.body().len()
                )),
                // A newer tap or the end of the screen cancelled it: nothing to show.
                Err(HttpsError::Cancelled) => None,
                Err(error) => Some(Failure::of(error).line().to_owned()),
            }
        };
        let done = move |shown: Option<String>| {
            if let Some(shown) = shown
                && calls.is_newest(number)
            {
                line.set(shown);
            }
        };
        if !spawn(work, done) {
            line.set(NOT_STARTED.to_owned());
        }
    };
    card((
        card_header("HTTPS", "measure server"),
        button("Send request").on_tap(send),
        result_line("HTTPS", LiveRegion::Polite, move || line.get()),
    ))
    .gap(SPACE.s)
}
