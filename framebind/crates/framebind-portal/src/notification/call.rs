//! Method calls to the portal. Sending is separate from waiting, so an answer can still be heard
//! after its show gave up. [`Answers`] keeps serial numbers only, no text.

use std::num::NonZeroU32;

use futures_lite::StreamExt;
use zbus::MessageStream;
use zbus::message::{Builder, Message, Type};

use super::slots::Link;
use crate::connection::{Connection, NO_REPLY, PORTAL, PORTAL_PATH, error_name};

/// The answers when there is no portal, or none with notifications.
const NO_NOTIFICATIONS: [&str; 5] = [
    "org.freedesktop.DBus.Error.ServiceUnknown",
    "org.freedesktop.DBus.Error.NameHasNoOwner",
    "org.freedesktop.DBus.Error.UnknownObject",
    "org.freedesktop.DBus.Error.UnknownInterface",
    "org.freedesktop.DBus.Error.UnknownMethod",
];

/// The start of the bus's errors when it cannot start the portal, by itself or through systemd.
const CANNOT_START: [&str; 2] = [
    "org.freedesktop.DBus.Error.Spawn.",
    "org.freedesktop.systemd1.",
];

/// The user turned the app's notifications off, or a sandbox keeps the app from the portal.
const REFUSALS: [&str; 2] = [
    "org.freedesktop.portal.Error.NotAllowed",
    "org.freedesktop.DBus.Error.AccessDenied",
];

const INVALID_ARGUMENT: &str = "org.freedesktop.portal.Error.InvalidArgument";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    NoNotifications,
    CannotStart,
    InvalidArgument,
    Disconnected,
    /// The portal left the bus without an answer. It may have carried the call out.
    PortalLeft,
    Failed,
}

impl Failure {
    pub(super) fn of(error: &zbus::Error) -> Failure {
        let Some(name) = error_name(error) else {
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

    /// Whether the portal certainly took no post.
    pub(super) fn is_refusal(self) -> bool {
        !matches!(self, Failure::Disconnected | Failure::PortalLeft)
    }
}

/// The answers that sent calls wait for. They arrive only while the connection is driven.
///
/// All come over one stream. `zbus` stops reading the socket when any stream is full, so a second
/// one that nobody reads could hold every answer back.
pub(super) struct Answers {
    connection: Connection,
    messages: MessageStream,
    awaited: Vec<NonZeroU32>,
}

impl Answers {
    /// Call it before sending, so that no answer is missed.
    pub(super) fn of(connection: &Connection) -> Answers {
        Answers {
            connection: connection.clone(),
            messages: MessageStream::from(connection),
            awaited: Vec::new(),
        }
    }

    pub(super) async fn send<const SLOTS: usize>(
        &mut self,
        link: &Link<SLOTS>,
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

    pub(super) fn is_awaited(&self) -> bool {
        !self.awaited.is_empty()
    }

    /// Waits until every call is answered or one fails. Returns the last answer.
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

    pub(super) fn connection(&self) -> Connection {
        self.connection.clone()
    }
}

pub(super) fn method(interface: &'static str, method: &'static str) -> Builder<'static> {
    Message::method_call(PORTAL_PATH, method)
        .destination(PORTAL)
        .interface(interface)
}

/// Guards a message on its way to the socket. If the send is dropped part-way, the bus would read
/// the next message as the rest of this one, so the connection is given up.
struct Sending<'a, const SLOTS: usize> {
    link: &'a Link<SLOTS>,
    connection: &'a Connection,
}

impl<const SLOTS: usize> Drop for Sending<'_, SLOTS> {
    fn drop(&mut self) {
        self.link.give_up(self.connection);
    }
}
