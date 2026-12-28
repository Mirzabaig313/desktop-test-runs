//! One call on the bus with its answer, and whose answer counts.
//!
//! A call goes to a program by its connection's own name, never by the service's: a program that
//! takes the service's name over meanwhile gets nothing. An answer counts when it comes from that
//! same program, or when it is the bus's own word that the program left.
//!
//! One stream takes every message of a call, and drops with it. It asks the bus for no signal, so
//! none waits on the connection while nothing uses it. The two threads that can use the connection
//! at once, a call's and an `unlock`'s, have a stream each and both read theirs: `zbus` stops
//! reading the socket when one is full.

use std::num::NonZeroU32;
use std::sync::Arc;

use framebind_plugin_secure_store::platform::ErrorCode;
use framebind_portal::{Connection, drive, within};
use futures_lite::{FutureExt, StreamExt};
use zbus::MessageStream;
use zbus::ObjectPath;
use zbus::message::{Body, Builder, Message, Type};
use zbus::wire::DynamicDeserialize;

use super::link::Link;
use super::prompt::Watched;

/// The bus's own name, path and interface.
pub(super) const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// The largest answer that is read, in bytes: well over a secret at its limit, and over a search at
/// its limit with paths of 1,000 bytes. `zbus` has read the message by then; what is made of it
/// here is bounded.
const MAX_ANSWER_BYTES: usize = 1 << 20;

/// The answers when the program that was called is gone, or knows the session no more.
const LOST: [&str; 5] = [
    "org.freedesktop.DBus.Error.ServiceUnknown",
    "org.freedesktop.DBus.Error.NameHasNoOwner",
    "org.freedesktop.DBus.Error.NoReply",
    "org.freedesktop.DBus.Error.Disconnected",
    "org.freedesktop.Secret.Error.NoSession",
];

/// The answers when an item or a collection is there no more. GLib says of an object that is gone
/// that it has no such method.
const GONE: [&str; 4] = [
    "org.freedesktop.Secret.Error.NoSuchObject",
    "org.freedesktop.DBus.Error.UnknownObject",
    "org.freedesktop.DBus.Error.UnknownInterface",
    "org.freedesktop.DBus.Error.UnknownMethod",
];

const IS_LOCKED: &str = "org.freedesktop.Secret.Error.IsLocked";
const INVALID_ARGUMENTS: &str = "org.freedesktop.DBus.Error.InvalidArgs";

/// Why a step has no good answer. It holds nothing that the service said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    /// There is no bus, no service, or none that can be used; or it refused for a reason that is
    /// not known here.
    Unavailable,
    /// The connection or the service is gone, or the session is.
    Lost,
    /// No answer came in time.
    TimedOut,
    /// The object that was asked is there no more.
    Gone,
    /// The service does not take what it was given, and changed nothing.
    NotTaken,
    Locked,
    /// The user closed the service's window.
    Refused,
    /// The `unlock` was cancelled.
    Cancelled,
    /// The answer is not of the form it has to have.
    Malformed,
    /// The same, of an item of the app's.
    Damaged,
}

impl Failure {
    /// What the error answer of the program `from` means. The bus is never lost by its own word:
    /// what it was asked for is not there.
    fn of_error(message: &Message, from: &str) -> Failure {
        if from == BUS {
            return Failure::Gone;
        }
        let header = message.header();
        let Some(name) = header.error_name() else {
            return Failure::Unavailable;
        };
        let name = name.as_str();
        if LOST.contains(&name) {
            Failure::Lost
        } else if GONE.contains(&name) {
            Failure::Gone
        } else if name == IS_LOCKED {
            Failure::Locked
        } else if name == INVALID_ARGUMENTS {
            Failure::NotTaken
        } else {
            Failure::Unavailable
        }
    }

    /// What the app hears.
    pub(super) fn code(self) -> ErrorCode {
        match self {
            Failure::Unavailable
            | Failure::Lost
            | Failure::Gone
            | Failure::NotTaken
            | Failure::Malformed => ErrorCode::Unavailable,
            Failure::TimedOut => ErrorCode::TimedOut,
            Failure::Locked => ErrorCode::Locked,
            Failure::Refused => ErrorCode::Refused,
            Failure::Cancelled => ErrorCode::Cancelled,
            Failure::Damaged => ErrorCode::Corrupt,
        }
    }

    /// The same for an answer about what an item of the app's is.
    pub(super) fn of_an_item(self) -> Failure {
        match self {
            Failure::Malformed => Failure::Damaged,
            failure => failure,
        }
    }
}

/// The start of a call of `method` on the object `path` of the program `to`.
pub(super) fn request<'a>(
    to: &'a str,
    path: &'a ObjectPath<'_>,
    interface: &'static str,
    method: &'static str,
) -> Builder<'a> {
    Message::method_call(path.as_ref(), method)
        .destination(to)
        .interface(interface)
}

/// What the body of an answer says, when it has the form of a `T`.
pub(super) fn read<'b, T: DynamicDeserialize<'b>>(body: &'b Body) -> Result<T, Failure> {
    body.deserialize().map_err(|_| Failure::Malformed)
}

/// Whether `message` is the answer of the program `from` to the call with the number `serial`, or
/// the bus's error in its place, when that program left. The bus writes the sender, so no program
/// can name another one.
pub(super) fn is_answer(message: &Message, serial: NonZeroU32, from: &str) -> bool {
    let header = message.header();
    let is_error = match header.message_type() {
        Type::Error => true,
        Type::MethodReturn => false,
        _ => return false,
    };
    let is_from = |sender: &str| sender == from || (is_error && sender == BUS);
    header.reply_serial() == Some(serial)
        && header
            .sender()
            .is_some_and(|sender| is_from(sender.as_str()))
}

/// One call's use of the connection.
pub(super) struct Line {
    link: Arc<Link>,
    connection: Connection,
    messages: MessageStream,
    step_ms: u32,
    /// The prompt whose end is waited for: the service can tell it between any two messages.
    pub(super) watched: Option<Watched>,
}

impl Line {
    pub(super) fn on(link: &Arc<Link>, connection: Connection, step_ms: u32) -> Line {
        Line {
            link: Arc::clone(link),
            messages: MessageStream::from(&connection),
            connection,
            step_ms,
            watched: None,
        }
    }

    pub(super) fn connection(&self) -> &Connection {
        &self.connection
    }

    /// Has the next call make a new connection.
    pub(super) fn give_up(&self) {
        self.link.give_up(&self.connection);
    }

    /// Calls the bus itself.
    pub(super) async fn ask_bus(
        &mut self,
        method: &'static str,
        name: &str,
    ) -> Result<Message, Failure> {
        let request = bus_request(method).build(&(name,));
        self.ask(BUS, request).await
    }

    /// Has the bus start the service `name`. The bus answers when the service has its name.
    pub(super) async fn start_service(&mut self, name: &str) -> Result<(), Failure> {
        let request = bus_request("StartServiceByName").build(&(name, 0_u32));
        self.ask(BUS, request).await.map(drop)
    }

    /// Sends `request` to the program `to` and waits for its answer, one step in all.
    pub(super) async fn ask(
        &mut self,
        to: &str,
        request: zbus::Result<Message>,
    ) -> Result<Message, Failure> {
        let request = request.map_err(|_| Failure::Unavailable)?;
        let step_ms = self.step_ms;
        let answer = within(step_ms, self.exchange(to, &request)).await;
        let answer = answer.unwrap_or(Err(Failure::TimedOut))?;
        if answer.message_type() == Type::Error {
            return Err(Failure::of_error(&answer, to));
        }
        if answer.body().len() > MAX_ANSWER_BYTES {
            return Err(Failure::Malformed);
        }
        Ok(answer)
    }

    async fn exchange(&mut self, to: &str, request: &Message) -> Result<Message, Failure> {
        let sending = Sending(self);
        let sent = sending.0.connection.send(request);
        let sent = sent.or(drive(&sending.0.connection)).await;
        std::mem::forget(sending);
        sent.map_err(|_| Failure::Lost)?;
        let serial = request.primary_header().serial_num();
        loop {
            let message = self.next().await?;
            if is_answer(&message, serial, to) {
                return Ok(message);
            }
        }
    }

    /// The next message of the connection, which the watched prompt has seen.
    pub(super) async fn next(&mut self) -> Result<Message, Failure> {
        let message = self.messages.next().or(drive(&self.connection)).await;
        let message = message.and_then(Result::ok).ok_or(Failure::Lost)?;
        if let Some(watched) = &mut self.watched {
            watched.see(&message);
        }
        Ok(message)
    }
}

fn bus_request(method: &'static str) -> Builder<'static> {
    Message::method_call(BUS_PATH, method)
        .destination(BUS)
        .interface(BUS)
}

/// A message on its way to the socket. One that is dropped may be written in part, and the bus
/// reads what comes next as the rest of it, so the connection takes no other.
struct Sending<'a>(&'a Line);

impl Drop for Sending<'_> {
    fn drop(&mut self) {
        self.0.give_up();
    }
}
