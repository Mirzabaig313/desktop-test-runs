//! The plugin's [`NetworkSource`] on Linux, over the desktop portal's
//! `org.freedesktop.portal.NetworkMonitor` on the session bus, through `zbus`.
//!
//! Connections are `framebind-portal`'s: the thread that uses one drives it in its own `block_on`.
//! A `state` call that finds no watch makes a connection for itself, on its own thread, and ends
//! it. A watch has one thread and one connection ([`watch`]). Whoever made a connection ends it
//! with [`end_connection`].
//!
//! Each step that waits for the bus or the portal has [`MAX_STATUS_CALL_MS`], and every value is
//! decoded strictly: a step that gives nothing in time, or gives anything but what the interface
//! documents, is "not known".

use std::cell::Cell;
use std::pin::Pin;
use std::sync::Arc;

use framebind_core::plugin::PluginError;
use framebind_plugin_connectivity::Connectivity;
use framebind_plugin_connectivity::platform::{NetworkSource, OnChange};
use framebind_portal::{
    Bus, Connection, PORTAL_PATH, block_on, connect, drive, end_connection, error_name,
    portal_object, within,
};
use futures_lite::stream::Stream;
use futures_lite::{FutureExt, StreamExt, future};
use zbus::proxy::MethodFlags;
use zbus::{OwnedStructure, Proxy, Variant};

use crate::portal_rules::connectivity_of;

mod watch;

#[cfg(test)]
mod tests;

use watch::Watch;

const NETWORK_MONITOR: &str = "org.freedesktop.portal.NetworkMonitor";
/// The bus's answer for a method the portal does not have.
const UNKNOWN_METHOD: &str = "org.freedesktop.DBus.Error.UnknownMethod";

/// The longest a whole `state` read takes, its connection included, and in a watch the longest
/// the connection with its subscriptions, and then each read, takes, in milliseconds. Past it the
/// state is "not known".
const MAX_STATUS_CALL_MS: u32 = 2_000;

/// The device's network as the desktop portal tells it. Dropped with a start in effect, it ends
/// that watch.
pub(crate) struct PortalSource {
    bus: Bus,
    watch: Arc<Watch>,
}

impl PortalSource {
    /// A source over the session bus. It connects to nothing.
    pub(crate) fn new() -> PortalSource {
        PortalSource::on(Bus::Session)
    }

    fn on(bus: Bus) -> PortalSource {
        PortalSource {
            bus,
            watch: Arc::default(),
        }
    }
}

impl NetworkSource for PortalSource {
    fn read(&self) -> Result<Connectivity, PluginError> {
        block_on(async {
            let mut connection = None;
            let state = in_time(read_once(&self.bus, &mut connection)).await;
            if let Some(connection) = connection {
                end_connection(connection).await;
            }
            state.ok_or(PluginError::Missing)
        })
    }

    fn start(&self, on_change: OnChange) -> Result<(), PluginError> {
        self.watch.start(&self.bus, on_change)
    }

    fn stop(&self) {
        self.watch.stop();
    }
}

impl Drop for PortalSource {
    fn drop(&mut self) {
        self.watch.stop();
    }
}

/// `step`'s value, or `None` when it has none after [`MAX_STATUS_CALL_MS`].
async fn in_time<T>(step: impl Future<Output = Option<T>>) -> Option<T> {
    within(MAX_STATUS_CALL_MS, step).await.flatten()
}

/// One read over a connection of its own, which it leaves in `connection` for the caller to
/// end, also when the read is dropped half way.
async fn read_once(bus: &Bus, connection: &mut Option<Connection>) -> Option<Connectivity> {
    let connection = &*connection.insert(connect(bus).await?);
    let read = async {
        let portal = network_monitor(connection).await?;
        status(&portal, IfAbsent::Start).await
    };
    read.or(drive(connection)).await
}

/// The portal's network monitor, with no property cache. It sends nothing.
async fn network_monitor(connection: &Connection) -> Option<Proxy<'static>> {
    portal_object(connection, PORTAL_PATH, NETWORK_MONITOR).await
}

/// What a call does when no portal is on the bus.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IfAbsent {
    /// The bus starts one, where it can.
    Start,
    /// The call fails.
    Fail,
}

/// Asks the portal for the state: `GetStatus`, of the interface's version 3, or the three calls of
/// version 2 where the portal has no such method.
async fn status(portal: &Proxy<'_>, if_absent: IfAbsent) -> Option<Connectivity> {
    match call(portal, "GetStatus", if_absent).await {
        Ok(reply) => read_status(&reply),
        Err(error) if error_name(&error).as_deref() == Some(UNKNOWN_METHOD) => {
            let (available, (metered, connectivity)) = future::zip(
                call(portal, "GetAvailable", IfAbsent::Fail),
                future::zip(
                    call(portal, "GetMetered", IfAbsent::Fail),
                    call(portal, "GetConnectivity", IfAbsent::Fail),
                ),
            )
            .await;
            connectivity_of(
                read_flag(&available.ok()?)?,
                read_flag(&metered.ok()?)?,
                read_number(&connectivity.ok()?)?,
            )
        }
        Err(_) => None,
    }
}

/// The values of the portal's answer to `method`, which takes none.
async fn call(
    portal: &Proxy<'_>,
    method: &'static str,
    if_absent: IfAbsent,
) -> zbus::Result<OwnedStructure> {
    let flags = match if_absent {
        IfAbsent::Start => MethodFlags::empty(),
        IfAbsent::Fail => MethodFlags::NO_AUTO_START,
    };
    let reply = portal.call_with_flags(method, flags, &()).await?;
    // Only a call that asks for no answer has none.
    reply.ok_or(zbus::Error::InvalidReply)
}

/// A `GetStatus` answer, `a{sv}` with `available` (`b`), `metered` (`b`) and `connectivity`
/// (`u`); `None` when one is missing or of another type. Other keys are not looked at.
fn read_status(reply: &OwnedStructure) -> Option<Connectivity> {
    let [Variant::Dict(status)] = reply.0.fields() else {
        return None;
    };
    let value = |key: &str| {
        status.iter().find_map(|(name, value)| match (name, value) {
            (Variant::Str(name), Variant::Variant(value)) if name.as_str() == key => Some(&**value),
            _ => None,
        })
    };
    match (
        value("available")?,
        value("metered")?,
        value("connectivity")?,
    ) {
        (Variant::Bool(available), Variant::Bool(metered), Variant::U32(connectivity)) => {
            connectivity_of(*available, *metered, *connectivity)
        }
        _ => None,
    }
}

/// An answer of one `b`.
fn read_flag(reply: &OwnedStructure) -> Option<bool> {
    match reply.0.fields() {
        [Variant::Bool(flag)] => Some(*flag),
        _ => None,
    }
}

/// An answer of one `u`.
fn read_number(reply: &OwnedStructure) -> Option<u32> {
    match reply.0.fields() {
        [Variant::U32(number)] => Some(*number),
        _ => None,
    }
}

/// What the bus tells a watch.
#[derive(Clone, Copy)]
enum Event {
    /// The portal says that the network changed.
    Changed,
    /// A portal came to the bus.
    Arrived,
    /// The portal left the bus.
    Left,
}

/// Follows the portal over `connection` and reports each state to `watch`, until the bus goes.
/// The caller ends the connection after it.
async fn follow(connection: &Connection, watch: &Watch) {
    let follow = async {
        // Subscribed before the first read, so no change after that read is lost.
        if let Some((portal, events)) = in_time(subscribe(connection)).await {
            follow_events(&portal, events, watch).await;
        }
    };
    follow.or(drive(connection)).await;
}

/// The portal and its events. Its `changed` signals are taken from the name's current owner only,
/// so another peer on the bus sends none.
async fn subscribe(
    connection: &Connection,
) -> Option<(Proxy<'static>, impl Stream<Item = Event> + Unpin)> {
    let portal = network_monitor(connection).await?;
    let owners = portal.receive_owner_changed().await.ok()?;
    let changes = portal.receive_signal("changed").await.ok()?;
    let owners = owners.map(|owner| match owner {
        Some(_) => Event::Arrived,
        None => Event::Left,
    });
    Some((portal, owners.or(changes.map(|_| Event::Changed))))
}

/// What a watch does next.
#[derive(Clone, Copy)]
enum Step {
    /// Asks the portal.
    Read(IfAbsent),
    /// Reports that no portal is there.
    ReportLeft,
}

impl From<Event> for Step {
    /// Only a listen starts a portal, so one that cannot run is not started again and again.
    fn from(event: Event) -> Step {
        match event {
            Event::Changed | Event::Arrived => Step::Read(IfAbsent::Fail),
            Event::Left => Step::ReportLeft,
        }
    }
}

/// What ends a watch's wait.
enum Woken {
    Next(Step),
    /// The answer that a read stopped waiting for.
    Answer(Option<Connectivity>),
    BusGone,
}

/// Reads and reports the state at the start, at each change, when a portal arrives and for each
/// new listen, until the bus goes. An answer that comes after its bound is reported when it comes.
async fn follow_events(
    portal: &Proxy<'_>,
    mut events: impl Stream<Item = Event> + Unpin,
    watch: &Watch,
) {
    let mut step = Step::Read(IfAbsent::Start);
    loop {
        // Taken while the read runs, so a burst of signals never fills the queue in front of the
        // answer. The last one is handled after it.
        let during = Cell::new(None);
        // The answer still waited for, after its bound.
        let mut late = None;
        let state = match step {
            Step::ReportLeft => None,
            Step::Read(if_absent) => {
                let mut answer = Box::pin(status(portal, if_absent));
                let read = in_time(async { Some(answer.as_mut().await) });
                let drain = async {
                    while let Some(event) = events.next().await {
                        during.set(Some(event));
                    }
                    future::pending().await
                };
                let read = read.or(drain).await;
                if read.is_none() {
                    late = Some(answer);
                }
                read.flatten()
            }
        };
        let mut told = watch.report(state);
        step = match during.get() {
            Some(event) => event.into(),
            None => loop {
                match wait(&mut events, late.as_mut(), watch, told).await {
                    Woken::Next(step) => break step,
                    Woken::Answer(state) => {
                        late = None;
                        told = watch.report(state);
                    }
                    Woken::BusGone => return,
                }
            },
        };
    }
}

/// Waits for a listen later than `told`, the next event, or the `late` answer.
async fn wait(
    events: &mut (impl Stream<Item = Event> + Unpin),
    late: Option<&mut Pin<Box<impl Future<Output = Option<Connectivity>>>>>,
    watch: &Watch,
    told: u64,
) -> Woken {
    let renewed = async {
        watch.renewed(told).await;
        Woken::Next(Step::Read(IfAbsent::Start))
    };
    let event = async {
        match events.next().await {
            Some(event) => Woken::Next(event.into()),
            None => Woken::BusGone,
        }
    };
    let answer = async {
        match late {
            Some(answer) => Woken::Answer(answer.await),
            None => future::pending().await,
        }
    };
    renewed.or(event).or(answer).await
}
