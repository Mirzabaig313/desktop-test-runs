//! The connection from its making to its end, and an object of the portal's on it.
//!
//! Every connection is made with `internal_executor(false)`, so `zbus` starts no executor thread.
//! Two threads of the crates under `zbus` serve it: `async-io`'s reactor (one per process, never
//! ended) and a thread of the `blocking` crate's pool, which makes the socket's `connect` and ends
//! after 500 ms idle.

use std::io::ErrorKind;
use std::time::Duration;

use futures_lite::FutureExt;
use zbus::address::transport::Transport;
use zbus::connection::Builder;
use zbus::proxy::CacheProperties;
use zbus::zvariant::ObjectPath;
use zbus::{Address, Connection, Proxy};

use crate::identity::register;

/// The desktop portal's name on the bus.
pub const PORTAL: &str = "org.freedesktop.portal.Desktop";

/// The path of the portal's own object.
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

/// The bus's answer when the portal left it before it answered.
pub(crate) const NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";

/// The longest [`end_connection`] runs a closed connection's last tasks, in milliseconds. They wait
/// for no other process: every read and write of a closed connection fails at once.
const MAX_CONNECTION_END_MS: u32 = 500;

/// The bus a half talks to.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Bus {
    /// The user's session bus, looked up in the environment at each connection.
    Session,
    /// The machine's system bus, for `systemd-logind`. No portal is on it, so none is told the
    /// app's id.
    System,
    /// The bus at this address, for a half's tests.
    At(Address),
}

impl Bus {
    fn address(&self) -> Option<Address> {
        match self {
            Bus::Session => Address::session().ok(),
            Bus::System => Address::system().ok(),
            Bus::At(address) => Some(address.clone()),
        }
    }
}

/// A new connection to `bus`; `None` when there is no bus. An address of another transport than a
/// Unix socket (a program to run, TCP) counts as none.
///
/// With an app id ([`set_app_id`](crate::set_app_id)) the portal is told it first
/// ([`register`]), which also starts a portal that does not run; not on [`Bus::System`].
///
/// It has no bound of its own: a caller puts it in [`within`], or races it with its stop. Dropped
/// half way it leaves nothing. The connection does nothing but in [`drive`], and every one is given
/// to [`end_connection`].
pub async fn connect(bus: &Bus) -> Option<Connection> {
    let connection = connect_without_portal(bus).await?;
    if !matches!(bus, Bus::System) {
        register(&connection).await;
    }
    Some(connection)
}

/// Why there is no connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoConnection {
    /// There is no bus: no address that may be used, no socket there, or nobody behind it.
    NoBus,
    /// There can be a bus. Something else failed.
    Failed,
}

/// [`connect`] for a half that talks to another service than the portal: the portal is told nothing
/// and is not started. The same rules hold, but for the end: a half that made no stream with a
/// match rule on the connection may drop its last clone in place of [`end_connection`]. The drop
/// closes the socket and waits for nothing, so a hook of a half may do it. The secure store's half
/// does.
pub async fn connect_without_portal(bus: &Bus) -> Option<Connection> {
    open(bus).await.ok()
}

/// [`connect_without_portal`], with the reason when there is none.
pub(crate) async fn open(bus: &Bus) -> Result<Connection, NoConnection> {
    let address = bus.address().ok_or(NoConnection::NoBus)?;
    if !matches!(address.transport(), Transport::Unix(_)) {
        return Err(NoConnection::NoBus);
    }
    let builder = Builder::address(address).map_err(|_| NoConnection::NoBus)?;
    let made = builder.internal_executor(false).build().await;
    made.map_err(|error| match error {
        zbus::Error::Connection(error, _) | zbus::Error::InputOutput(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) =>
        {
            NoConnection::NoBus
        }
        _ => NoConnection::Failed,
    })
}

/// Runs the connection's own tasks on the calling thread, and never ends: raced with what uses the
/// connection, whose answers come by it alone.
pub async fn drive<T>(connection: &Connection) -> T {
    loop {
        connection.executor().tick().await;
    }
}

/// `step`'s value, or `None` when it has none after `bound_ms` milliseconds, at which `step` is
/// dropped.
pub async fn within<T>(bound_ms: u32, step: impl Future<Output = T>) -> Option<T> {
    let late = async {
        async_io::Timer::after(Duration::from_millis(bound_ms.into())).await;
        None
    };
    async { Some(step.await) }.or(late).await
}

/// The interface `interface` of the portal's object at `path`, with no property cache; `None` for a
/// path or an interface that is no name of one. It sends nothing.
///
/// A signal stream of it takes signals from the current owner of the portal's name only. A program
/// that takes the name over is the owner then: a half that waits for one program's answer compares
/// the sender too.
pub async fn portal_object<P>(
    connection: &Connection,
    path: P,
    interface: &'static str,
) -> Option<Proxy<'static>>
where
    P: TryInto<ObjectPath<'static>>,
    P::Error: Into<zbus::Error>,
{
    zbus::proxy::Builder::<Proxy<'static>>::new(connection)
        .destination(PORTAL)
        .ok()?
        .path(path)
        .ok()?
        .interface(interface)
        .ok()?
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()
}

/// Ends `connection`: closes its socket, then runs its executor until no task is left, for at most
/// 500 ms.
///
/// Every connection of [`connect`]'s ends here, on a thread that may block for that long, never in
/// a hook of a half. The caller has dropped every future, stream, proxy and other clone that used
/// the connection, after a panic too. After it the bus has let the connection go and the process
/// holds neither its socket nor its memory. Past the bound they stay until the process ends.
///
/// Without it a connection that had a signal stream is never freed: the drop of a stream with a
/// match rule leaves a task on the connection's own executor that holds the connection (`zbus`
/// 5.19.0, `message_stream.rs`, `Drop for Inner`).
pub async fn end_connection(connection: Connection) {
    let tasks = connection.executor().clone();
    let end = async {
        // First, so that a task which writes or waits for an answer fails and ends. An error says
        // that the peer closed it already.
        let _ = connection.close().await;
        while !tasks.is_empty() {
            tasks.tick().await;
        }
    };
    let _ = within(MAX_CONNECTION_END_MS, end).await;
}
