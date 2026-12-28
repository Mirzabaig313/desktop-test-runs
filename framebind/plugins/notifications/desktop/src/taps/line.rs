//! One connection's work: the look whether the bus can start the app, the request for its name, and
//! the calls that come then.
//!
//! All of it goes over one stream of messages. `zbus` stops reading the socket while a stream is
//! full, so a call of its own beside this stream could wait for an answer that nobody reads.

use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use framebind_plugin_notifications::platform::TapSink;
use framebind_portal::{
    Bus, Connection, block_on, connect_without_portal, drive, end_connection,
    keep_activation_token, within,
};
use futures_lite::{FutureExt, StreamExt};
use zbus::MessageStream;
use zbus::message::{Builder, Flags, Message, Type};

use super::call::{AppCall, read_call};
use super::{End, MAX_BUS_CALL_MS, MAX_STANDING_WAIT_MS, Shared, Standing, caught};

/// The bus's own name, which is its interface too, and its object. The bus writes the sender of every
/// message, so nobody else sends under that name.
pub(super) const BUS: &str = "org.freedesktop.DBus";
pub(super) const BUS_PATH: &str = "/org/freedesktop/DBus";

/// How many messages wait for the thread. With more the socket is not read, and the bus keeps them,
/// up to its own limit for one connection. One is enough: the thread that reads the socket is the
/// one that takes them.
pub(super) const MAX_QUEUED_CALLS: usize = 1;

/// How soon after a tap the next one is told, in milliseconds. Of those that come sooner the newest
/// is told when the time is over, so that a flood of calls reaches the app four times a second at
/// most.
pub(super) const MIN_TAP_INTERVAL_MS: u32 = 250;

/// The answers of `RequestName`: the app has the name, waits for it behind another program, and has
/// had it before.
const IS_OWNER: u32 = 1;
const IS_IN_QUEUE: u32 = 2;
const WAS_OWNER: u32 = 4;

/// The error for every call that is refused, whatever is wrong with it.
const REFUSED: &str = "org.freedesktop.DBus.Error.AccessDenied";

/// Whether the bus can start the app, over a connection of its own; `None` when it does not say.
pub(super) fn look(bus: &Bus, app_id: &str) -> Option<bool> {
    caught(|| {
        block_on(async {
            let mut connection = None;
            let looked = async {
                let connection = &*connection.insert(connect_without_portal(bus).await?);
                let names = async {
                    let interface = Some(BUS);
                    let ask = "ListActivatableNames";
                    let names = connection.call_method(interface, BUS_PATH, interface, ask, &());
                    holds(&names.await.ok()?, app_id)
                };
                names.or(drive(connection)).await
            };
            let looked = within(MAX_STANDING_WAIT_MS, looked).await.flatten();
            if let Some(connection) = connection {
                end_connection(connection).await;
            }
            looked
        })
    })
    .flatten()
}

/// Whether the bus's list of names has `app_id`.
fn holds(names: &Message, app_id: &str) -> Option<bool> {
    let body = names.body();
    let names = body.deserialize::<Vec<&str>>().ok()?;
    Some(names.contains(&app_id))
}

/// A connection for the app's calls, with a short queue.
pub(super) async fn connect(bus: &Bus) -> Option<Connection> {
    let mut connection = connect_without_portal(bus).await?;
    const MAX_QUEUED: NonZeroUsize = NonZeroUsize::new(MAX_QUEUED_CALLS).expect("not 0");
    connection.set_max_queued(MAX_QUEUED);
    Some(connection)
}

/// The path of an app's object, as every desktop makes it from the id.
pub(super) fn object_path(app_id: &str) -> String {
    format!("/{}", app_id.replace('.', "/").replace('-', "_"))
}

/// Takes the app's name and serves its calls, until the bus goes or refuses. The caller ends the
/// connection after it.
pub(super) async fn serve(
    connection: &Connection,
    app_id: &str,
    shared: &Shared,
    relay: &mut Relay<'_>,
) -> End {
    let mut line = Line {
        connection,
        // Before the name: the call that started the app comes right behind it.
        messages: MessageStream::from(connection),
        app_id,
        path: object_path(app_id),
        shared,
        relay,
    };
    let work = async {
        let taken = within(MAX_BUS_CALL_MS, line.take_name()).await;
        if let Err(end) = taken.unwrap_or(Err(End::Lost)) {
            return end;
        }
        while let Some(message) = line.next().await {
            line.handle(&message).await;
        }
        End::Lost
    };
    work.or(drive(connection)).await
}

struct Line<'a, 'sink> {
    connection: &'a Connection,
    messages: MessageStream,
    app_id: &'a str,
    path: String,
    shared: &'a Shared,
    relay: &'a mut Relay<'sink>,
}

impl Line<'_, '_> {
    /// Looks whether the bus can start the app, and asks for the app's name only then. With no
    /// flags, so that nobody takes the name away, and one that is taken is waited for.
    async fn take_name(&mut self) -> Result<(), End> {
        let names = self
            .ask(bus_method("ListActivatableNames").build(&()))
            .await?;
        let can_start = holds(&names, self.app_id).ok_or(End::Lost)?;
        self.shared.set_can_start(can_start);
        if !can_start {
            return Err(End::Refused);
        }
        let request = bus_method("RequestName").build(&(self.app_id, 0_u32));
        let answer = self.ask(request).await?;
        let standing = match answer.body().deserialize::<u32>() {
            Ok(IS_OWNER | WAS_OWNER) => Standing::Told,
            Ok(IS_IN_QUEUE) => Standing::NotTold,
            _ => return Err(End::Lost),
        };
        self.shared.set_standing(standing);
        Ok(())
    }

    /// Sends `call` to the bus itself, and handles what comes before its answer.
    ///
    /// # Errors
    ///
    /// `Refused` for an error of the bus's, `Lost` when the connection ends.
    async fn ask(&mut self, call: zbus::Result<Message>) -> Result<Message, End> {
        let call = call.map_err(|_| End::Lost)?;
        let serial = call.primary_header().serial_num();
        let sent = self.connection.send(&call).await;
        sent.map_err(|_| End::Lost)?;
        while let Some(message) = self.next().await {
            if is_from_bus(&message) && message.header().reply_serial() == Some(serial) {
                let is_error = message.message_type() == Type::Error;
                return if is_error {
                    Err(End::Refused)
                } else {
                    Ok(message)
                };
            }
            self.handle(&message).await;
        }
        Err(End::Lost)
    }

    /// The next message, with the waiting tap told when its time comes; `None` once the connection
    /// ended.
    async fn next(&mut self) -> Option<Message> {
        loop {
            let Some(wait_ms) = self.relay.wait_ms() else {
                return self.messages.next().await?.ok();
            };
            if wait_ms > 0
                && let Some(message) = within(wait_ms, self.messages.next()).await
            {
                return message?.ok();
            }
            self.relay.tell_waiting();
        }
    }

    async fn handle(&mut self, message: &Message) {
        match message.message_type() {
            Type::MethodCall => self.answer(message).await,
            Type::Signal if self.is_name_acquired(message) => {
                self.shared.set_standing(Standing::Told);
            }
            _ => {}
        }
    }

    /// Whether the bus says that the app has its name now, as it does once the program before it in
    /// the queue is gone.
    fn is_name_acquired(&self, message: &Message) -> bool {
        let header = message.header();
        let member = header.member().map(|member| member.as_str());
        let body = message.body();
        is_from_bus(message)
            && member == Some("NameAcquired")
            && body
                .deserialize::<&str>()
                .is_ok_and(|name| name == self.app_id)
    }

    /// The token is kept first: the tap wakes the host, which looks for it then.
    async fn answer(&mut self, message: &Message) {
        let call = read_call(message, &self.path);
        let is_taken = call.is_some();
        if let Some(AppCall::Tap { target, token }) = call {
            if let Some(token) = token {
                keep_activation_token(&token);
            }
            self.relay.take(target);
        }
        if !wants_answer(message) {
            return;
        }
        // A caller that is gone needs no answer, and a bus that is gone ends the stream.
        let header = message.header();
        let _ = if is_taken {
            self.connection.reply(&header, &()).await
        } else {
            let text = "the app has no such action";
            self.connection.reply_error(&header, REFUSED, &text).await
        };
    }
}

/// The start of a call of the bus's own `method`.
fn bus_method(method: &'static str) -> Builder<'static> {
    Message::method_call(BUS_PATH, method)
        .destination(BUS)
        .interface(BUS)
}

/// Whether the caller waits for an answer. The bus passes on none that nobody asked for.
pub(super) fn wants_answer(message: &Message) -> bool {
    let flags = message.primary_header().flags();
    !flags.contains(Flags::NO_REPLY_EXPECTED)
}

fn is_from_bus(message: &Message) -> bool {
    let header = message.header();
    header.sender().is_some_and(|sender| sender.as_str() == BUS)
}

/// Gives the taps to the engine, at most one in [`MIN_TAP_INTERVAL_MS`].
pub(super) struct Relay<'a> {
    sink: &'a TapSink,
    /// The newest tap that came too soon.
    waiting: Option<(u32, u32)>,
    told_at: Option<Instant>,
}

impl<'a> Relay<'a> {
    pub(super) fn new(sink: &'a TapSink) -> Relay<'a> {
        Relay {
            sink,
            waiting: None,
            told_at: None,
        }
    }

    fn take(&mut self, tap: (u32, u32)) {
        self.waiting = Some(tap);
        if self.wait_ms() == Some(0) {
            self.tell_waiting();
        }
    }

    /// How long the waiting tap still waits, in milliseconds; `None` with none.
    fn wait_ms(&self) -> Option<u32> {
        self.waiting?;
        let interval = Duration::from_millis(MIN_TAP_INTERVAL_MS.into());
        let left = self.told_at.map_or(Duration::ZERO, |told_at| {
            interval.saturating_sub(told_at.elapsed())
        });
        Some(u32::try_from(left.as_micros().div_ceil(1_000)).unwrap_or(u32::MAX))
    }

    /// Tells the engine of the waiting tap now.
    pub(super) fn tell_waiting(&mut self) {
        if let Some((id, place)) = self.waiting.take() {
            self.told_at = Some(Instant::now());
            self.sink.tell(id.into(), place.into());
        }
    }
}
