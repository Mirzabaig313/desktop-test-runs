//! Opening, driving and ending a connection.
//!
//! Every connection has its own [`Tasks`], so `zbus` starts no thread and a connection only makes
//! progress inside [`drive`]. `async-io`'s reactor is the one extra thread of the process.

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

/// The bus's answer when the portal left before it answered.
pub(crate) const NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";

/// In milliseconds. Every read and write of a closed connection fails at once, so its tasks end
/// soon.
const MAX_CONNECTION_END_MS: u32 = 500;

/// The bus a half talks to.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Bus {
    /// The user's session bus, looked up in the environment at each connection.
    Session,
    /// The machine's system bus, for `systemd-logind`. It has no portal, so nothing is registered.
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

/// A connection to a bus. Clones share it. It makes progress only in [`drive`], and ends with the
/// last clone, along with any stream or proxy still made from it.
#[derive(Clone, Debug)]
pub struct Connection {
    /// Drops before `tasks`, which then ends what this one leaves there.
    connection: zbus::Connection,
    tasks: Tasks,
}

impl Connection {
    /// How many messages may wait in each stream of all messages made from here on. While one is
    /// full, the socket is not read.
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

/// Runs `future` on the calling thread until it is done. A connection it uses only runs if the
/// future includes [`drive`].
pub fn block_on<T>(future: impl Future<Output = T>) -> T {
    async_io::block_on(future)
}

/// The D-Bus name of the error a call was answered with. `None` for an error that is no answer.
///
/// `zbus` keeps the errors that D-Bus itself defines in one variant and all others in another. This
/// looks at both.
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

/// Connects to `bus`. `None` when there is no bus, or when its address is not a Unix socket: one
/// that names a program to run, or TCP, is never used.
///
/// If an app id is set ([`set_app_id`](crate::set_app_id)), the portal is told it first
/// ([`register`]), which also starts a portal that does not run. [`Bus::System`] is left out.
///
/// There is no time limit: wrap it in [`within`], or race it with a stop. Dropping it half way
/// leaves nothing behind. End every connection with [`end_connection`].
pub async fn connect(bus: &Bus) -> Option<Connection> {
    let connection = connect_without_portal(bus).await?;
    if !matches!(bus, Bus::System) {
        register(&connection).await;
    }
    Some(connection)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoConnection {
    /// No address that may be used, no socket there, or nobody behind it.
    NoBus,
    /// There may be a bus, but something else failed.
    Failed,
}

/// [`connect`] for a half that talks to a service other than the portal: the portal is neither told
/// anything nor started.
///
/// A half that made no stream with a match rule may drop the last clone in place of
/// [`end_connection`]. The drop closes the socket without waiting, so it is safe in a hook of a
/// half.
pub async fn connect_without_portal(bus: &Bus) -> Option<Connection> {
    open(bus).await.ok()
}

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
    // An address can name the one bus it is for.
    let is_other = |guid: &Guid<'_>| guid.as_str() != connection.server_guid().as_str();
    if address.guid().is_some_and(is_other) {
        return Err(NoConnection::Failed);
    }
    Ok(Connection { connection, tasks })
}

/// Runs the connection's tasks on the calling thread. It never returns, so race it with what uses
/// the connection.
pub async fn drive<T>(connection: &Connection) -> T {
    connection.tasks.run().await
}

/// The value of `step`, or `None` if it takes longer than `bound_ms` milliseconds. `step` is then
/// dropped.
pub async fn within<T>(bound_ms: u32, step: impl Future<Output = T>) -> Option<T> {
    let late = async {
        async_io::Timer::after(Duration::from_millis(bound_ms.into())).await;
        None
    };
    async { Some(step.await) }.or(late).await
}

/// A proxy for `interface` of the portal's object at `path`, with no property cache. `None` if
/// either is not a valid name. It sends nothing.
///
/// Its signal streams take signals from the current owner of the portal's name only. A program that
/// takes the name over becomes the owner, so a half that waits for one program's answer must
/// compare the sender too.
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

/// Ends `connection`: closes its socket and runs its tasks until none is left, for at most 500 ms.
/// Tasks left after that are dropped, so the socket and the memory are always freed.
///
/// Call it on a thread that may block that long, never in a hook of a half. Drop every future,
/// stream, proxy and other clone of the connection first, also after a panic.
///
/// Dropping a stream with a match rule spawns a task that asks the bus to forget the rule (`Drop
/// for Inner` in `zbus` 6.9.0's `message_stream.rs`), which is why there are tasks to run out.
pub async fn end_connection(connection: Connection) {
    let Connection { connection, tasks } = connection;
    let end = async {
        // Closed first, so that a task which writes or waits for an answer fails and ends. An error
        // means that the peer closed it already.
        let _ = connection.close().await;
        tasks.run_out().await;
    };
    let _ = within(MAX_CONNECTION_END_MS, end).await;
}
