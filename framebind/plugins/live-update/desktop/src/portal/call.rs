//! One method call to the portal, sent apart from the wait for its answer: a post that its show
//! gave up on can still be heard, and no text is kept for that ([`Answer`] holds a number).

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
        if NO_NOTIFICATIONS.contains(&name)
            || REFUSALS.contains(&name)
            || CANNOT_START.iter().any(|start| name.starts_with(start))
        {
            return Failure::NoNotifications;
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

/// The answer that a sent call waits for. It comes only while something drives the connection.
pub(super) struct Answer {
    messages: MessageStream,
    serial: NonZeroU32,
}

impl Answer {
    pub(super) async fn wait(&mut self) -> Result<Message, Failure> {
        while let Some(message) = self.messages.next().await {
            let message = message.map_err(|_| Failure::Disconnected)?;
            if message.header().reply_serial() != Some(self.serial) {
                continue;
            }
            return match message.message_type() {
                Type::Error => Err(Failure::of(&message.into())),
                _ => Ok(message),
            };
        }
        Err(Failure::Disconnected)
    }

    /// The connection that the answer comes over.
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

/// Sends `message`. The portal gets one connection's calls in the order they were sent.
pub(super) async fn send(
    link: &Link,
    connection: &Connection,
    message: zbus::Result<Message>,
) -> Result<Answer, Failure> {
    let message = message.map_err(|_| Failure::Failed)?;
    let answer = Answer {
        // Before the call, so its answer is not missed.
        messages: MessageStream::from(connection),
        serial: message.primary_header().serial_num(),
    };
    let sending = Sending { link, connection };
    connection
        .send(&message)
        .await
        .map_err(|_| Failure::Disconnected)?;
    std::mem::forget(sending);
    Ok(answer)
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
