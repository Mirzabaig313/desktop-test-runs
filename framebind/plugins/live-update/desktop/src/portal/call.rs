//! The method calls to the portal, sent apart from the wait for their answers: a post that its show
//! gave up on can still be heard, and no text is kept for that ([`Answers`] holds numbers).

use std::num::NonZeroU32;

use framebind_portal::{PORTAL, PORTAL_PATH};
use futures_lite::StreamExt;
use zbus::message::{Builder, Message, Type};
use zbus::{Connection, MessageStream};

use super::link::Link;

/// The bus's and the portal's answers where there is no portal, or none with notifications.
const NO_NOTIFICATIONS: [&str; 5] = [
    "org.freedesktop.DBus.Error.ServiceUnknown",
    "org.freedesktop.DBus.Error.NameHasNoOwner",
    "org.freedesktop.DBus.Error.UnknownObject",
    "org.freedesktop.DBus.Error.UnknownInterface",
    "org.freedesktop.DBus.Error.UnknownMethod",
];

/// How the errors start that the bus answers when it cannot start the portal, by itself or through
/// systemd.
const CANNOT_START: [&str; 2] = [
    "org.freedesktop.DBus.Error.Spawn.",
    "org.freedesktop.systemd1.",
];

/// The portal's answer where the user turned the app's notifications off, and the bus's where a
/// sandbox keeps the app from the portal.
const REFUSALS: [&str; 2] = [
    "org.freedesktop.portal.Error.NotAllowed",
    "org.freedesktop.DBus.Error.AccessDenied",
];

/// The portal's answer for a key or a value that it does not know.
const INVALID_ARGUMENT: &str = "org.freedesktop.portal.Error.InvalidArgument";

/// The bus's answer when the portal left it before it answered.
const NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";

/// Why a call has no good answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    /// There is no bus, no portal, or none with notifications for this app.
    NoNotifications,
    /// There is a portal, and it did not start. What it posted before can be on screen.
    CannotStart,
    /// The portal does not know a key or a value of the notification.
    InvalidArgument,
    /// The connection ended.
    Disconnected,
    /// The portal left the bus with the call unanswered. It may have carried it out.
    PortalLeft,
    /// Any other error.
    Failed,
}

impl Failure {
    fn of(error: &zbus::Error) -> Failure {
        let zbus::Error::MethodError(name, _, _) = error else {
            return Failure::Failed;
        };
        let name = name.as_str();
        if NO_NOTIFICATIONS.contains(&name) || REFUSALS.contains(&name) {
            return Failure::NoNotifications;
        }
        if CANNOT_START.iter().any(|start| name.starts_with(start)) {
            return Failure::CannotStart;
        }
        match name {
            INVALID_ARGUMENT => Failure::InvalidArgument,
            NO_REPLY => Failure::PortalLeft,
            _ => Failure::Failed,
        }
    }

    /// Whether the portal took no post for it.
    pub(super) fn is_refusal(self) -> bool {
        !matches!(self, Failure::Disconnected | Failure::PortalLeft)
    }
}

/// The answers that sent calls wait for. They come only while something drives the connection.
///
/// All come over one stream: `zbus` stops reading the socket when any stream of a connection is
/// full, so a second one that nobody reads could hold every answer back.
pub(super) struct Answers {
    messages: MessageStream,
    awaited: Vec<NonZeroU32>,
}

impl Answers {
    /// Made before the calls are sent, so that no answer is missed.
    pub(super) fn of(connection: &Connection) -> Answers {
        Answers {
            messages: MessageStream::from(connection),
            awaited: Vec::new(),
        }
    }

    /// Sends `message`. The portal gets one connection's calls in the order they were sent.
    pub(super) async fn send(
        &mut self,
        link: &Link,
        message: zbus::Result<Message>,
    ) -> Result<(), Failure> {
        let message = message.map_err(|_| Failure::Failed)?;
        let connection = self.connection();
        let sending = Sending {
            link,
            connection: &connection,
        };
        connection
            .send(&message)
            .await
            .map_err(|_| Failure::Disconnected)?;
        std::mem::forget(sending);
        self.awaited.push(message.primary_header().serial_num());
        Ok(())
    }

    /// Whether a call was sent that has no answer.
    pub(super) fn is_awaited(&self) -> bool {
        !self.awaited.is_empty()
    }

    /// Waits until every call has its answer, or one has an error: the last answer.
    pub(super) async fn wait(&mut self) -> Result<Option<Message>, Failure> {
        let mut last = None;
        while !self.awaited.is_empty() {
            let message = self.messages.next().await;
            let message = message.and_then(Result::ok).ok_or(Failure::Disconnected)?;
            let serial = message.header().reply_serial();
            let Some(at) = self.awaited.iter().position(|own| Some(*own) == serial) else {
                continue;
            };
            self.awaited.swap_remove(at);
            if message.message_type() == Type::Error {
                return Err(Failure::of(&message.into()));
            }
            last = Some(message);
        }
        Ok(last)
    }

    /// The connection that the answers come over.
    pub(super) fn connection(&self) -> Connection {
        Connection::from(&self.messages)
    }
}

/// The start of a call of the portal's `method`.
pub(super) fn method(
    interface: &'static str,
    method: &'static str,
) -> zbus::Result<Builder<'static>> {
    Message::method_call(PORTAL_PATH, method)?
        .destination(PORTAL)?
        .interface(interface)
}

/// A message on its way to the socket. One that is dropped may be written in part, and the bus
/// reads what comes next as the rest of it, so the connection takes no other.
struct Sending<'a> {
    link: &'a Link,
    connection: &'a Connection,
}

impl Drop for Sending<'_> {
    fn drop(&mut self) {
        self.link.give_up(self.connection);
    }
}
