//! What the tests of this crate and of the plugin halves on it share: a private `dbus-daemon`, a
//! portal the test serves on it, another program on the bus, and a bus that never answers.
//!
//! A half's test module includes this file by its path, as the `public_api` tests include
//! `framebind-core/tests/surface`, so it is in no package and no package depends on it. It needs
//! `dbus-daemon`, and `setpriv` (util-linux), which ties the daemon to the test.
#![allow(
    dead_code,
    reason = "each crate that includes this file uses its own part of it"
)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_portal::{Bus, Connection, PORTAL, block_on, connect, drive, end_connection, within};
use futures_lite::{FutureExt, StreamExt};
use zbus::fdo::{DBusProxy, RequestNameFlags};
use zbus::message::{Message, Type};
use zbus::{Address, MessageStream};

/// A hang guard only: every wait ends by the event it waits for.
pub(crate) const LONG: Duration = Duration::from_secs(10);

/// [`LONG`], for a wait on the bus.
const LONG_MS: u32 = 10_000;

/// How long [`Peer::count_left`] waits for one more connection to leave.
const MAX_LEAVE_WAIT_MS: u32 = 2_000;

/// Locks a test's mutex; a panic of another test thread does not hide this one's result.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A folder in the temporary one, deleted when this drops.
pub(crate) struct TestFolder(pub(crate) PathBuf);

impl TestFolder {
    pub(crate) fn new(name: &str) -> TestFolder {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let number = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("framebind-portal-{}-{number}-{name}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).expect("the test's folder is new");
        TestFolder(path)
    }

    pub(crate) fn file(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).expect("a file");
        path
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Starts the daemon on the configuration it is given, with its address printed to the socket that
/// is its standard input. It has neither output of the test's, so it holds no pipe of the test run
/// open, and the system kills it when the test's thread ends, however that ends.
const DAEMON_SCRIPT: &str = "exec setpriv --pdeathsig KILL dbus-daemon --config-file=\"$0\" \
     --nofork --nopidfile --print-address=1 >&0 2>/dev/null";

/// A process that is killed and waited for when this drops, by a failed assertion too.
struct KilledOnDrop(Child);

impl Drop for KilledOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The daemon's configuration and its socket, in the bus's folder.
const CONFIG: &str = "bus.conf";
const SOCKET: &str = "socket";

/// How long a daemon waits for a program that it started, in milliseconds, as in a session's own
/// configuration.
const DEFAULT_START_MS: u32 = 120_000;

/// Starts a daemon on the configuration `config`: it and its address.
fn start_daemon(config: &Path) -> (KilledOnDrop, Address) {
    let (output, theirs) = UnixStream::pair().expect("a socket pair");
    output
        .set_read_timeout(Some(LONG))
        .expect("the wait for the address is bounded");
    let daemon = Command::new("sh")
        .args(["-c", DAEMON_SCRIPT])
        .arg(config)
        .stdin(OwnedFd::from(theirs))
        .spawn()
        .expect("sh starts");
    // Held from here on, so nothing below leaves the daemon behind.
    let daemon = KilledOnDrop(daemon);
    let mut line = String::new();
    BufReader::new(output)
        .read_line(&mut line)
        .expect("dbus-daemon gives its address in time");
    let line = line.trim();
    assert!(
        !line.is_empty(),
        "dbus-daemon did not start: this test needs it, and setpriv"
    );
    let address = Address::from_str(line).expect("the address parses");
    (daemon, address)
}

/// A private `dbus-daemon`, which ends when this drops. It starts no service of the machine's.
pub(crate) struct TestBus {
    daemon: KilledOnDrop,
    pub(crate) address: Address,
    pub(crate) folder: TestFolder,
}

impl TestBus {
    /// A bus that starts nothing.
    pub(crate) fn start() -> TestBus {
        TestBus::on(TestFolder::new("bus"), DEFAULT_START_MS)
    }

    /// A bus that starts a program for the portal's name: the command line `program` gives for the
    /// bus's folder.
    pub(crate) fn that_starts(program: impl FnOnce(&Path) -> String) -> TestBus {
        TestBus::that_starts_for(PORTAL, program)
    }

    /// The same for the service `name`.
    pub(crate) fn that_starts_for(name: &str, program: impl FnOnce(&Path) -> String) -> TestBus {
        TestBus::that_waits_for(DEFAULT_START_MS, name, program)
    }

    /// The same, where the daemon kills a program that did not take the name `start_ms`
    /// milliseconds after its start.
    pub(crate) fn that_waits_for(
        start_ms: u32,
        name: &str,
        program: impl FnOnce(&Path) -> String,
    ) -> TestBus {
        let folder = TestFolder::new("bus");
        let program = program(&folder.0);
        let service = format!("[D-BUS Service]\nName={name}\nExec={program}\n");
        folder.file("portal.service", service);
        TestBus::on(folder, start_ms)
    }

    fn on(folder: TestFolder, start_ms: u32) -> TestBus {
        let path = folder.0.display();
        let text = format!(
            "<busconfig><type>session</type><listen>unix:path={path}/{SOCKET}</listen>\
             <servicedir>{path}</servicedir><policy context=\"default\">\
             <allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/>\
             </policy><limit name=\"service_start_timeout\">{start_ms}</limit></busconfig>"
        );
        let config = folder.file(CONFIG, text);
        let (daemon, address) = start_daemon(&config);
        TestBus {
            daemon,
            address,
            folder,
        }
    }

    pub(crate) fn bus(&self) -> Bus {
        Bus::At(self.address.clone())
    }

    /// The bus's address without the number of the daemon behind it, as a session's address is: it
    /// holds for the one that [`restart`](TestBus::restart) starts too.
    pub(crate) fn lasting_address(&self) -> Address {
        let address = format!("unix:path={}/{SOCKET}", self.folder.0.display());
        Address::from_str(&address).expect("the address parses")
    }

    /// Ends the daemon, and with it every connection to it.
    pub(crate) fn stop(&mut self) {
        let _ = self.daemon.0.kill();
        let _ = self.daemon.0.wait();
    }

    /// Ends the daemon and starts a new one at the same socket.
    pub(crate) fn restart(&mut self) {
        self.stop();
        (self.daemon, self.address) = start_daemon(&self.folder.0.join(CONFIG));
    }

    /// Stops the daemon where it is: the bus takes and gives nothing more.
    pub(crate) fn freeze(&self) {
        let pid = self.daemon.0.id().to_string();
        let sent = Command::new("kill").args(["-STOP", &pid]).status();
        assert!(sent.expect("kill runs").success());
    }
}

/// `work`'s value; panics when it has none in time.
pub(crate) fn bounded<T>(work: impl Future<Output = T>) -> T {
    block_on(within(LONG_MS, work)).expect("the test's own work on the bus ends in time")
}

/// Another program on a [`TestBus`]: a connection of the test's own.
pub(crate) struct Peer(Option<Connection>);

impl Peer {
    pub(crate) fn join(bus: &TestBus) -> Peer {
        Peer::join_at(&bus.address)
    }

    /// On the bus at `address`, for a process that did not start it.
    pub(crate) fn join_at(address: &Address) -> Peer {
        let connection = bounded(connect(&Bus::At(address.clone())));
        Peer(Some(connection.expect("the bus takes the peer")))
    }

    pub(crate) fn connection(&self) -> &Connection {
        self.0.as_ref().expect("held until the drop")
    }

    /// Runs `work` while this connection's own tasks run.
    pub(crate) fn run<T>(&self, work: impl Future<Output = zbus::Result<T>>) -> T {
        bounded(work.or(drive(self.connection()))).expect("the bus answers")
    }

    /// Returns once the bus did all that this connection asked for: it takes one connection's
    /// messages in order.
    pub(crate) fn wait_for_bus(&self) {
        self.count_connections();
    }

    /// How many connections the bus has, this one included.
    pub(crate) fn count_connections(&self) -> usize {
        let names = self.run(async {
            let bus = DBusProxy::new(self.connection()).await?;
            Ok(bus.list_names().await?)
        });
        names.iter().filter(|name| name.starts_with(':')).count()
    }

    /// How many of the connections `names` are still on the bus, once those that end have left it:
    /// each that leaves is waited for, and none left to wait for is found by a time limit.
    pub(crate) fn count_left(&self, names: &[String]) -> usize {
        self.run(async {
            let bus = DBusProxy::new(self.connection()).await?;
            let mut changes = bus.receive_name_owner_changed().await?;
            loop {
                let on_bus = bus.list_names().await?;
                let left = names
                    .iter()
                    .filter(|name| on_bus.iter().any(|other| other.as_str() == name.as_str()))
                    .count();
                if left == 0 {
                    return Ok(left);
                }
                let change = within(MAX_LEAVE_WAIT_MS, changes.next()).await;
                if change.flatten().is_none() {
                    return Ok(left);
                }
            }
        })
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        if let Some(connection) = self.0.take() {
            block_on(end_connection(connection));
        }
    }
}

/// A program that writes its own bytes to the bus, for messages that `zbus` does not make.
pub(crate) struct RawPeer(UnixStream);

impl RawPeer {
    pub(crate) fn join(bus: &TestBus) -> RawPeer {
        RawPeer::greet(bus, "")
    }

    /// One that may send file descriptors.
    pub(crate) fn with_descriptors(bus: &TestBus) -> RawPeer {
        RawPeer::greet(bus, "NEGOTIATE_UNIX_FD\r\n")
    }

    pub(crate) fn socket(&self) -> &UnixStream {
        &self.0
    }

    /// `asks` is what it says between its name and the end of the greeting.
    fn greet(bus: &TestBus, asks: &str) -> RawPeer {
        let socket = UnixStream::connect(bus.folder.0.join(SOCKET)).expect("the bus takes it");
        socket.set_read_timeout(Some(LONG)).expect("a bound is set");
        let uid = std::fs::metadata("/proc/self").expect("Linux").uid();
        let uid: String = uid
            .to_string()
            .bytes()
            .map(|b| format!("{b:02x}"))
            .collect();
        let peer = RawPeer(socket);
        peer.send(format!("\0AUTH EXTERNAL {uid}\r\n").as_bytes());
        let mut answer = String::new();
        BufReader::new(&peer.0)
            .read_line(&mut answer)
            .expect("the bus answers");
        assert!(answer.starts_with("OK "), "{answer}");
        if !asks.is_empty() {
            peer.send(asks.as_bytes());
            answer.clear();
            BufReader::new(&peer.0)
                .read_line(&mut answer)
                .expect("the bus answers");
            assert!(answer.starts_with("AGREE_"), "{answer}");
        }
        peer.send(b"BEGIN\r\n");
        let bus = "org.freedesktop.DBus";
        let hello = Message::method_call("/org/freedesktop/DBus", "Hello")
            .destination(bus)
            .interface(bus)
            .build(&());
        peer.send(hello.expect("a call").data());
        peer
    }

    pub(crate) fn send(&self, bytes: &[u8]) {
        let mut socket = &self.0;
        socket.write_all(bytes).expect("the bus reads");
    }

    /// Returns once the bus took all that was sent: it answers a call sent behind it, or, when it
    /// refused some of that, closes the connection.
    pub(crate) fn wait_for_bus(&self) {
        let bus = "org.freedesktop.DBus";
        let fields = [(2, bus), (3, "GetId"), (6, bus)];
        let mut call = raw_signal(0, "/org/freedesktop/DBus", &fields);
        // The same bytes as a method call, with a serial of its own.
        const METHOD_CALL: u8 = 1;
        const SERIAL: u8 = 201;
        call[1] = METHOD_CALL;
        call[8] = SERIAL;
        self.send(&call);
        // The answer's `REPLY_SERIAL` field: its code, the signature `u`, and the serial.
        let answer = [5, 1, b'u', 0, SERIAL, 0, 0, 0];
        let mut taken: Vec<u8> = Vec::new();
        let mut bytes = [0; 4_096];
        while !taken.windows(answer.len()).any(|part| part == answer) {
            match (&self.0).read(&mut bytes).expect("the bus answers in time") {
                0 => return,
                len => taken.extend(&bytes[..len]),
            }
        }
    }
}

/// The portal's name on a [`TestBus`], held by one thread that drives its connection and has the
/// test's `answer` take each call. Dropped, it leaves the bus.
pub(crate) struct PortalService {
    connection: Option<Connection>,
    /// Disconnected when the thread ended its connection.
    served: Receiver<()>,
}

impl PortalService {
    /// Takes the portal's name, also from a service that has it.
    pub(crate) fn serve(
        address: &Address,
        answer: impl AsyncFn(&Connection, Message) + Send + 'static,
    ) -> PortalService {
        PortalService::serve_as(PORTAL, address, answer)
    }

    /// The same under the service name `name`.
    pub(crate) fn serve_as(
        name: &'static str,
        address: &Address,
        answer: impl AsyncFn(&Connection, Message) + Send + 'static,
    ) -> PortalService {
        let (ready_to, ready) = mpsc::channel();
        let (serving, served) = mpsc::channel::<()>();
        let bus = Bus::At(address.clone());
        thread::spawn(move || {
            let _serving = serving;
            let connection = bounded(connect(&bus)).expect("the bus takes the portal");
            let serve = async {
                let mut messages = MessageStream::from(&connection);
                let flags =
                    RequestNameFlags::ALLOW_REPLACEMENT | RequestNameFlags::REPLACE_EXISTING;
                connection
                    .request_name_with_flags(name, flags)
                    .await
                    .expect("the bus gives the name");
                let _ = ready_to.send(connection.clone());
                // Until the drop closes the connection.
                while let Some(Ok(message)) = messages.next().await {
                    if message.message_type() == Type::MethodCall {
                        answer(&connection, message).await;
                    }
                }
            };
            block_on(serve.or(drive(&connection)));
            block_on(end_connection(connection));
        });
        PortalService {
            connection: Some(ready.recv_timeout(LONG).expect("the portal is on the bus")),
            served,
        }
    }

    pub(crate) fn connection(&self) -> &Connection {
        self.connection.as_ref().expect("held until the drop")
    }

    /// Its connection's own name on the bus.
    pub(crate) fn name(&self) -> String {
        let name = self.connection().unique_name();
        name.expect("the bus named it").to_string()
    }
}

impl Drop for PortalService {
    fn drop(&mut self) {
        if let Some(connection) = self.connection.take() {
            // Bounded, and quiet: this can run while a failed test unwinds.
            let _ = block_on(within(
                LONG_MS,
                zbus::Connection::clone(&connection).close(),
            ));
            let _ = self.served.recv_timeout(LONG);
        }
    }
}

/// A Unix socket in a folder of its own that takes connections and never answers one.
pub(crate) struct SilentBus {
    _folder: TestFolder,
    pub(crate) address: Address,
    taken: Receiver<UnixStream>,
}

impl SilentBus {
    pub(crate) fn new() -> SilentBus {
        let folder = TestFolder::new("silent");
        let path = folder.0.join("bus");
        let listener = UnixListener::bind(&path).expect("the socket binds");
        let (taken_to, taken) = mpsc::channel();
        thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                if taken_to.send(stream).is_err() {
                    return;
                }
            }
        });
        let address = format!("unix:path={}", path.display());
        SilentBus {
            _folder: folder,
            address: Address::from_str(&address).expect("the address parses"),
            taken,
        }
    }

    /// The next connection's end, which stays open while the test holds it.
    pub(crate) fn wait_taken(&self) -> UnixStream {
        self.taken.recv_timeout(LONG).expect("the half connects")
    }
}

/// A bus that passes on what the test gives it: a socket in front of a [`TestBus`], with every byte
/// carried both ways. It stands for a bus that passes unknown header fields on, as `dbus-broker` does
/// and the `dbus-daemon` of the tests does not.
pub(crate) struct Relay {
    _folder: TestFolder,
    pub(crate) address: Address,
    /// The newest connection's client.
    client: Arc<Mutex<Option<Client>>>,
}

/// Locked while a part of a message is written.
type Client = Arc<Mutex<UnixStream>>;

/// What a [`Relay`] does with what the client says, besides carrying it.
#[derive(Clone, Copy, Default)]
struct Manners {
    /// It closes a connection whose client says more than the first line of the greeting before that
    /// is answered, as `xdg-dbus-proxy` before 0.1.6 does.
    is_strict: bool,
    /// Bytes for the client, and the text at whose first mention by it they go out.
    flood: Option<(&'static str, &'static [u8])>,
}

impl Relay {
    pub(crate) fn before(bus: &TestBus) -> Relay {
        Relay::with(bus, Manners::default())
    }

    /// One that has the client wait for the answer to its first line.
    pub(crate) fn strict(bus: &TestBus) -> Relay {
        let is_strict = true;
        Relay::with(
            bus,
            Manners {
                is_strict,
                flood: None,
            },
        )
    }

    /// One that gives `flood` to the client as soon as that says `cue`, before the bus hears it.
    pub(crate) fn flooding(bus: &TestBus, cue: &'static str, flood: Vec<u8>) -> Relay {
        let flood = Some((cue, &*flood.leak()));
        Relay::with(
            bus,
            Manners {
                is_strict: false,
                flood,
            },
        )
    }

    fn with(bus: &TestBus, manners: Manners) -> Relay {
        let folder = TestFolder::new("relay");
        let path = folder.0.join(SOCKET);
        let listener = UnixListener::bind(&path).expect("the socket binds");
        let address = format!("unix:path={}", path.display());
        Relay::on(bus, folder, listener, &address, manners)
    }

    /// One at an abstract address, which is no file.
    pub(crate) fn abstract_one(bus: &TestBus) -> Relay {
        let folder = TestFolder::new("abstract");
        let name = folder.0.display().to_string();
        let socket = SocketAddr::from_abstract_name(&name).expect("a name");
        let listener = UnixListener::bind_addr(&socket).expect("the socket binds");
        let address = format!("unix:abstract={name}");
        Relay::on(bus, folder, listener, &address, Manners::default())
    }

    fn on(
        bus: &TestBus,
        folder: TestFolder,
        listener: UnixListener,
        address: &str,
        manners: Manners,
    ) -> Relay {
        let bus_path = bus.folder.0.join(SOCKET);
        let newest = Arc::new(Mutex::new(None));
        let client = Arc::clone(&newest);
        thread::spawn(move || {
            while let Ok((client, _)) = listener.accept() {
                // Without the bus the client is turned away.
                if let Ok(bus) = UnixStream::connect(&bus_path) {
                    *lock(&newest) = Some(Relay::carry(client, bus, manners));
                }
            }
        });
        Relay {
            _folder: folder,
            address: Address::from_str(address).expect("the address parses"),
            client,
        }
    }

    /// Carries what `client` and `bus` say to the other, on two threads that end with either.
    fn carry(client: UnixStream, bus: UnixStream, manners: Manners) -> Client {
        let from_client = client.try_clone().expect("a second handle");
        let to_bus = bus.try_clone().expect("a second handle");
        let client = Arc::new(Mutex::new(client));
        let to_client = Arc::clone(&client);
        thread::spawn(move || {
            let _ = Relay::carry_to_bus(&from_client, &to_bus, &to_client, manners);
            let _ = to_bus.shutdown(Shutdown::Both);
            let _ = from_client.shutdown(Shutdown::Both);
        });
        let to_client = Arc::clone(&client);
        thread::spawn(move || {
            let mut bytes = [0; 4_096];
            while let Ok(len @ 1..) = (&bus).read(&mut bytes) {
                if lock(&to_client).write_all(&bytes[..len]).is_err() {
                    break;
                }
            }
            let _ = lock(&to_client).shutdown(Shutdown::Both);
        });
        client
    }

    fn carry_to_bus(
        mut from_client: &UnixStream,
        mut to_bus: &UnixStream,
        to_client: &Client,
        mut manners: Manners,
    ) -> std::io::Result<()> {
        let mut bytes = [0; 4_096];
        if manners.is_strict {
            let len = from_client.read(&mut bytes)?;
            let first = &bytes[..len];
            let end = first.windows(2).position(|pair| pair == b"\r\n");
            // Long enough for more to come from a client that does not wait.
            from_client.set_read_timeout(Some(Duration::from_millis(50)))?;
            let mut more = [0; 1];
            let has_more = matches!(from_client.read(&mut more), Ok(1));
            if end.is_none_or(|end| end + 2 != len) || has_more {
                return Ok(());
            }
            from_client.set_read_timeout(None)?;
            to_bus.write_all(first)?;
        }
        loop {
            let len = from_client.read(&mut bytes)?;
            if len == 0 {
                return Ok(());
            }
            let said = &bytes[..len];
            if let Some((cue, flood)) = manners.flood
                && said.windows(cue.len()).any(|part| part == cue.as_bytes())
            {
                manners.flood = None;
                let to_client = Arc::clone(to_client);
                let (begun_to, begun) = mpsc::channel();
                // Apart, so that a client which reads nothing does not hold up what it says. The bus's
                // answer waits behind the whole flood.
                thread::spawn(move || {
                    let mut to_client = lock(&to_client);
                    let _ = begun_to.send(());
                    to_client.write_all(flood)
                });
                let _ = begun.recv();
            }
            to_bus.write_all(said)?;
        }
    }

    /// Gives `message` to the client of the newest connection. The bus is quiet then, so that it
    /// stands between two whole messages.
    pub(crate) fn pass_on(&self, message: &[u8]) {
        let client = lock(&self.client).clone().expect("a client connected");
        let written = lock(&client).write_all(message);
        written.expect("the client's socket takes it");
    }

    /// Ends the newest connection.
    pub(crate) fn cut(&self) {
        if let Some(client) = lock(&self.client).take() {
            let _ = lock(&client).shutdown(Shutdown::Both);
        }
    }
}

/// A header field with a code that the D-Bus specification does not have.
pub(crate) const UNKNOWN_FIELD: u8 = 200;

/// A flag that the D-Bus specification does not have.
pub(crate) const UNKNOWN_FLAG: u8 = 0x80;

/// The bytes of a signal with `flags` and the text header fields `fields`, each with its code. A
/// path is of another type than the other texts, so it has a parameter of its own.
pub(crate) fn raw_signal(flags: u8, path: &str, fields: &[(u8, &str)]) -> Vec<u8> {
    const PATH_FIELD: u8 = 1;
    let mut array = Vec::new();
    let path = (PATH_FIELD, b'o', path);
    let texts = fields.iter().map(|(code, text)| (*code, b's', *text));
    for (code, kind, text) in std::iter::once(path).chain(texts) {
        array.resize(array.len().next_multiple_of(8), 0);
        array.extend([code, 1, kind, 0]);
        array.extend(u32::try_from(text.len()).expect("short").to_le_bytes());
        array.extend(text.as_bytes());
        array.push(0);
    }
    const SIGNAL: u8 = 4;
    const VERSION: u8 = 1;
    let mut message = vec![b'l', SIGNAL, flags, VERSION];
    let array_len = u32::try_from(array.len()).expect("short");
    // No body, and any serial but 0.
    for number in [0, 77, array_len] {
        message.extend(number.to_le_bytes());
    }
    message.extend(array);
    message.resize(message.len().next_multiple_of(8), 0);
    message
}

/// Waits until the peer of `stream` closed its end.
pub(crate) fn wait_closed(mut stream: UnixStream) {
    stream.set_read_timeout(Some(LONG)).expect("a bound is set");
    let mut taken: Vec<u8> = Vec::new();
    stream
        .read_to_end(&mut taken)
        .expect("the peer closes in time");
}

/// Addresses with no bus that may be used: nothing at the socket, TCP, and a program to run, which
/// would make the file `made` in `folder`. `zbus` takes the last for an address only with its feature
/// `unixexec`, which another crate can turn on; it is left out where nothing did.
pub(crate) fn addresses_of_no_bus(folder: &TestFolder) -> Vec<Address> {
    let folder = folder.0.display();
    let missing = format!("unix:path={folder}/missing");
    let tcp = "tcp:host=127.0.0.1,port=9".to_owned();
    let program = format!("unixexec:path=/usr/bin/touch,argv1={folder}/made");
    [missing, tcp]
        .map(|address| Address::from_str(&address).expect("the address parses"))
        .into_iter()
        .chain(Address::from_str(&program).ok())
        .collect()
}

/// The names of this process's threads, as Linux keeps them: 15 bytes of each.
pub(crate) fn thread_names() -> Vec<String> {
    std::fs::read_dir("/proc/self/task")
        .expect("Linux lists the threads")
        .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
        .map(|name| name.trim_end().to_owned())
        .collect()
}

/// Whether a thread of this name is one that `zbus` started, or a library under it other than
/// `async-io`, whose reactor thread is the one that may run.
pub(crate) fn is_thread_of_zbus(name: &str) -> bool {
    ["zbus", "zruntime", "blocking"]
        .iter()
        .any(|theirs| name.starts_with(theirs))
}

/// How often the threads of this process, but the calling one, went to sleep since their start.
pub(crate) fn sleeps_of_others() -> u64 {
    let own = std::fs::read_link("/proc/thread-self").expect("Linux names the thread");
    std::fs::read_dir("/proc/self/task")
        .expect("Linux lists the threads")
        .filter_map(Result::ok)
        .filter(|task| Some(task.file_name().as_os_str()) != own.file_name())
        .filter_map(|task| std::fs::read_to_string(task.path().join("status")).ok())
        .filter_map(|status| {
            let count = status
                .lines()
                .find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"))?;
            count.trim().parse::<u64>().ok()
        })
        .sum()
}

/// How many sockets this process has open.
pub(crate) fn open_sockets() -> usize {
    std::fs::read_dir("/proc/self/fd")
        .expect("Linux lists the descriptors")
        .filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
        .filter(|target| target.to_string_lossy().starts_with("socket:"))
        .count()
}

/// Set in the process that runs one test alone.
const ALONE: &str = "FRAMEBIND_PORTAL_TEST_ALONE";

/// Whether this process runs `test`, named by its whole path, alone, so that what it counts is the
/// test's own. If not, runs it so in a process of its own and checks that it passed.
pub(crate) fn is_alone(test: &str) -> bool {
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let output = Command::new("timeout")
        .args(["--kill-after=5", "60"])
        .arg(std::env::current_exe().expect("this test's program"))
        .args(["--exact", "--include-ignored", test])
        .env(ALONE, "1")
        .output()
        .expect("the test runs alone");
    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{shown}");
    assert!(shown.contains("1 passed"), "the test ran: {shown}");
    false
}
