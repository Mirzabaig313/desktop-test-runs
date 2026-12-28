//! The portal the test serves on a private bus, and what another program on it can send a pick.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use framebind_portal::Connection;
use framebind_portal::{PORTAL, PORTAL_PATH};
use zbus::Address;
use zbus::message::Message;
use zbus::{ObjectPath, Variant};

use super::super::{FILE_CHOOSER, REQUEST};
use super::fixture::{LONG, Peer, PortalService, bounded, lock};

/// Tells `caller`, in the bus's words, that the portal's name is `peer`'s now.
pub(super) fn claim_the_portal(peer: &Peer, caller: &str) {
    let connection = peer.connection();
    let own = connection.unique_name().expect("the bus named it").as_str();
    let (path, bus) = ("/org/freedesktop/DBus", "org.freedesktop.DBus");
    let change = (PORTAL, "", own);
    peer.run(connection.emit_signal(Some(caller), path, bus, "NameOwnerChanged", &change));
}

/// Sends `caller` a `Response` of `peer`'s that says it comes from the request at `path`.
pub(super) fn respond_as(peer: &Peer, caller: &str, path: &str, uri: &str) {
    bounded(send_response(
        peer.connection(),
        caller,
        path,
        0,
        uris(&[uri]),
    ));
    peer.wait_for_bus();
}

/// How the fake portal answers `OpenFile`.
#[derive(Clone, Copy)]
pub(super) enum Opening {
    /// The handle of the caller's token.
    Handle,
    /// Another request's handle.
    Other(&'static str),
    /// A text in place of a handle.
    Text,
    /// The `Response` of a closed dialog, and then the handle.
    ClosedFirst,
    /// The error of this name.
    Error(&'static str),
    /// Nothing, until the test answers.
    Held,
}

/// What a `Response` carries beside its number.
pub(super) type Results = Vec<(&'static str, Variant<'static>)>;

pub(super) fn uris(uris: &[&str]) -> Results {
    let uris: Vec<String> = uris.iter().map(|uri| (*uri).to_owned()).collect();
    vec![("uris", Variant::from(uris))]
}

/// One call the portal got.
pub(super) struct OpenCall {
    message: Message,
    pub(super) caller: String,
    pub(super) parent: String,
    pub(super) title: String,
    /// The options, as `zvariant` writes them, by name.
    pub(super) options: HashMap<String, String>,
    /// The path the request has, from the caller's name and token.
    pub(super) path: String,
}

impl OpenCall {
    fn read(message: &Message) -> OpenCall {
        let caller = sender_of(message);
        let body = message.body();
        let (parent, title, options) = body
            .deserialize::<(String, String, HashMap<String, Variant<'_>>)>()
            .expect("`OpenFile` has the published arguments");
        let Some(Variant::Str(token)) = options.get("handle_token") else {
            panic!("the caller gives a token");
        };
        let sender = caller.trim_start_matches(':').replace('.', "_");
        let path = format!("{PORTAL_PATH}/request/{sender}/{token}");
        let options = options
            .iter()
            .map(|(name, value)| (name.clone(), value.to_string()))
            .collect();
        OpenCall {
            message: message.clone(),
            caller,
            parent,
            title,
            options,
            path,
        }
    }
}

fn sender_of(message: &Message) -> String {
    let header = message.header();
    header.sender().expect("the bus names it").to_string()
}

/// One `Close` the portal got.
pub(super) struct CloseCall {
    pub(super) caller: String,
    pub(super) path: String,
}

#[derive(Clone, Copy)]
struct Script {
    opening: Opening,
    answers_close: bool,
}

/// The portal on a private bus. Dropped, it leaves the bus.
pub(super) struct FakePortal {
    script: Arc<Mutex<Script>>,
    opened: Receiver<OpenCall>,
    closed: Receiver<CloseCall>,
    service: PortalService,
}

impl FakePortal {
    pub(super) fn serve(address: &Address, opening: Opening) -> FakePortal {
        let script = Arc::new(Mutex::new(Script {
            opening,
            answers_close: true,
        }));
        let (opened_to, opened) = mpsc::channel();
        let (closed_to, closed) = mpsc::channel();
        let desk = Desk {
            script: Arc::clone(&script),
            opened: opened_to,
            closed: closed_to,
        };
        FakePortal {
            script,
            opened,
            closed,
            service: PortalService::serve(address, async move |connection, message| {
                desk.answer(connection, &message).await;
            }),
        }
    }

    pub(super) fn answer_openings(&self, opening: Opening) {
        lock(&self.script).opening = opening;
    }

    pub(super) fn answer_no_close(&self) {
        lock(&self.script).answers_close = false;
    }

    pub(super) fn wait_open(&self) -> OpenCall {
        self.opened
            .recv_timeout(LONG)
            .expect("`OpenFile` is called")
    }

    pub(super) fn wait_close(&self) -> CloseCall {
        self.closed.recv_timeout(LONG).expect("`Close` is called")
    }

    /// The `Close` calls it got so far that no wait took.
    pub(super) fn closes(&self) -> usize {
        self.closed.try_iter().count()
    }

    /// Answers a held `OpenFile` with its handle.
    pub(super) fn answer_held(&self, call: &OpenCall) {
        bounded(send_handle(
            self.service.connection(),
            &call.message,
            &call.path,
        ));
    }

    /// The end of the dialog of `call`.
    pub(super) fn respond(&self, call: &OpenCall, response: u32, results: Results) {
        self.respond_at(call, &call.path, response, results);
    }

    /// A `Response` to the caller of `call` from the request at `path`.
    pub(super) fn respond_at(&self, call: &OpenCall, path: &str, response: u32, results: Results) {
        self.respond_to(&call.caller, path, response, results);
    }

    /// A `Response` to `caller` from the request at `path`.
    pub(super) fn respond_to(&self, caller: &str, path: &str, response: u32, results: Results) {
        let sent = send_response(self.service.connection(), caller, path, response, results);
        bounded(sent);
    }

    /// Its connection's own name on the bus.
    pub(super) fn name(&self) -> String {
        self.service.name()
    }

    /// A signal of this body in place of a `Response`.
    pub(super) fn respond_with_text(&self, call: &OpenCall) {
        let sent = self.service.connection().emit_signal(
            Some(call.caller.as_str()),
            call.path.as_str(),
            REQUEST,
            "Response",
            &"file:///etc/hosts",
        );
        bounded(sent).expect("the signal is sent");
    }
}

async fn send_handle(connection: &Connection, call: &Message, path: &str) {
    let path = ObjectPath::try_from(path).expect("an object path");
    // A caller that left the bus gets nothing.
    let _ = connection.reply(&call.header(), &path).await;
}

async fn send_response(
    connection: &Connection,
    caller: &str,
    path: &str,
    response: u32,
    results: Results,
) {
    let results: HashMap<&str, Variant<'_>> = results.into_iter().collect();
    connection
        .emit_signal(
            Some(caller),
            path,
            REQUEST,
            "Response",
            &(response, results),
        )
        .await
        .expect("the signal is sent");
}

/// What the portal's thread answers by and tells of.
struct Desk {
    script: Arc<Mutex<Script>>,
    opened: Sender<OpenCall>,
    closed: Sender<CloseCall>,
}

impl Desk {
    async fn answer(&self, connection: &Connection, message: &Message) {
        let script = *lock(&self.script);
        let header = message.header();
        let interface = header.interface().map(ToString::to_string);
        let path = header.path().expect("a call names its path").to_string();
        match interface.as_deref() {
            Some(FILE_CHOOSER) => {
                assert_eq!(path, PORTAL_PATH);
                let call = OpenCall::read(message);
                let (caller, path) = (call.caller.clone(), call.path.clone());
                // Told first: a test that waits for the call knows that the pick is on its way.
                let _ = self.opened.send(call);
                open(connection, message, script.opening, &caller, &path).await;
            }
            Some(REQUEST) => {
                let caller = sender_of(message);
                let _ = self.closed.send(CloseCall { caller, path });
                if script.answers_close {
                    let _ = connection.reply(&header, &()).await;
                }
            }
            _ => {
                let unknown = "org.freedesktop.DBus.Error.UnknownInterface";
                let _ = connection.reply_error(&header, unknown, &"").await;
            }
        }
    }
}

async fn open(
    connection: &Connection,
    message: &Message,
    opening: Opening,
    caller: &str,
    path: &str,
) {
    match opening {
        Opening::Handle => send_handle(connection, message, path).await,
        Opening::Other(other) => send_handle(connection, message, other).await,
        Opening::Text => {
            let _ = connection.reply(&message.header(), &path).await;
        }
        Opening::ClosedFirst => {
            send_response(connection, caller, path, 1, Vec::new()).await;
            send_handle(connection, message, path).await;
        }
        Opening::Error(name) => {
            let _ = connection
                .reply_error(&message.header(), name, &"a test's error")
                .await;
        }
        Opening::Held => {}
    }
}
