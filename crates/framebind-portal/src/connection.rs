//! The connection from its making to its end, and an object of the portal's on it.
//!
//! Every connection runs on [`Tasks`] of its own, so `zbus` starts no thread and a connection does
//! nothing but in [`drive`]. One thread beside the caller's serves it: `async-io`'s reactor, one per
//! process and never ended.

use std::io::ErrorKind;
use std::num::NonZeroUsize;
use std::ops::Deref;
use std::time::Duration;

use futures_lite::FutureExt;
use zbus::address::transport::Transport;
use zbus::connection::Builder;
use zbus::fdo;
use zbus::names::ErrorName;
use zbus::proxy::CacheProperties;
use zbus::{Address, DBusError, Guid, MessageStream, ObjectPath, Proxy};

use crate::identity::register;
use crate::runtime::Tasks;
use crate::socket::BusSocket;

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

/// A connection to a bus, whose clones are one connection. It does nothing but in [`drive`], and what
/// it needs to do anything goes with the last clone: a stream or a proxy that is left has ended.
#[derive(Clone, Debug)]
pub struct Connection {
    /// Drops before the tasks, whose drop then ends what this left there.
    connection: zbus::Connection,
    tasks: Tasks,
}

impl Connection {
    /// How many messages may wait in a stream of every message that is made from here on. While one
    /// is full, the socket is not read.
    pub fn set_max_queued(&mut self, max_queued: NonZeroUsize) {
        self.connection.set_max_queued(max_queued);
    }
}

impl Deref for Connection {
    type Target = zbus::Connection;

    fn deref(&self) -> &zbus::Connection {
        &self.connection
    }
}

impl From<&Connection> for MessageStream {
    fn from(connection: &Connection) -> MessageStream {
        MessageStream::from(&connection.connection)
    }
}

/// Runs `future` on the calling thread until it is done. A connection that it uses runs only where
/// the future has [`drive`] in it.
pub fn block_on<T>(future: impl Future<Output = T>) -> T {
    async_io::block_on(future)
}

/// The name of the error that a call was answered with; `None` for an error that is no answer.
///
/// `zbus` gives the errors that D-Bus itself names in one variant and every other in another, so a
/// match on one of the two misses names.
pub fn error_name(error: &zbus::Error) -> Option<ErrorName<'_>> {
    match error {
        zbus::Error::MethodError(name, _, _) => Some(name.into()),
        zbus::Error::FDO(error) => match &**error {
            fdo::Error::ZBus(error) => error_name(error),
            named => Some(named.name()),
        },
        _ => None,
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
    let Transport::Unix(unix) = address.transport() else {
        return Err(NoConnection::NoBus);
    };
    let socket = BusSocket::connect(unix.path()).await;
    let socket = socket.map_err(|error| match error.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => NoConnection::NoBus,
        _ => NoConnection::Failed,
    })?;
    let tasks = Tasks::default();
    let builder = Builder::socket(socket).runtime(tasks.runtime());
    let connection = builder.build().await.map_err(|_| NoConnection::Failed)?;
    // An address can name the one bus that it is for.
    let is_other = |guid: &Guid<'_>| guid.as_str() != connection.server_guid().as_str();
    if address.guid().is_some_and(is_other) {
        return Err(NoConnection::Failed);
    }
    Ok(Connection { connection, tasks })
}

/// Runs the connection's own tasks on the calling thread, and never ends: raced with what uses the
/// connection, whose answers come by it alone.
pub async fn drive<T>(connection: &Connection) -> T {
    connection.tasks.run().await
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
        .path(path)
        .interface(interface)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()
}

/// Ends `connection`: closes its socket, then runs its tasks until none is left, for at most 500 ms.
///
/// Every connection of [`connect`]'s ends here, on a thread that may block for that long, never in
/// a hook of a half. The caller has dropped every future, stream, proxy and other clone that used
/// the connection, after a panic too. After it the bus has let the connection go and the process
/// holds neither its socket nor its memory. Past the bound the tasks that are left are dropped, and
/// both go with them.
///
/// The drop of a stream with a match rule leaves such a task, which would ask the bus to forget the
/// rule (`zbus` 6.9.0, `message_stream.rs`, `Drop for Inner`).
pub async fn end_connection(connection: Connection) {
    let Connection { connection, tasks } = connection;
    let end = async {
        // First, so that a task which writes or waits for an answer fails and ends. An error says
        // that the peer closed it already.
        let _ = connection.close().await;
        tasks.run_out().await;
    };
    let _ = within(MAX_CONNECTION_END_MS, end).await;
}
