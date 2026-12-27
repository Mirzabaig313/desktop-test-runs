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

use std::io::{BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use framebind_portal::{Bus, PORTAL, connect, drive, end_connection, within};
use futures_lite::{FutureExt, StreamExt};
use zbus::fdo::{DBusProxy, RequestNameFlags};
use zbus::message::{Message, Type};
use zbus::{Address, Connection, MessageStream};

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
    zbus::block_on(within(LONG_MS, work)).expect("the test's own work on the bus ends in time")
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
            zbus::block_on(end_connection(connection));
        }
    }
}

/// A program that writes its own bytes to the bus, for messages that `zbus` does not make.
pub(crate) struct RawPeer(UnixStream);

impl RawPeer {
    pub(crate) fn join(bus: &TestBus) -> RawPeer {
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
        peer.send(b"BEGIN\r\n");
        let bus = "org.freedesktop.DBus";
        let hello = Message::method_call("/org/freedesktop/DBus", "Hello")
            .and_then(|call| call.destination(bus)?.interface(bus)?.build(&()));
        peer.send(hello.expect("a call").data());
        peer
    }

    pub(crate) fn send(&self, bytes: &[u8]) {
        let mut socket = &self.0;
        socket.write_all(bytes).expect("the bus reads");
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
                let flags = RequestNameFlags::AllowReplacement | RequestNameFlags::ReplaceExisting;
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
            zbus::block_on(serve.or(drive(&connection)));
            zbus::block_on(end_connection(connection));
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
            let _ = zbus::block_on(within(LONG_MS, connection.close()));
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

/// Waits until the peer of `stream` closed its end.
pub(crate) fn wait_closed(mut stream: UnixStream) {
    use std::io::Read;

    stream.set_read_timeout(Some(LONG)).expect("a bound is set");
    let mut taken = Vec::new();
    stream
        .read_to_end(&mut taken)
        .expect("the peer closes in time");
}

/// Three addresses with no bus that may be used: nothing at the socket, a program to run, which
/// would make the file `made` in `folder`, and TCP.
pub(crate) fn addresses_of_no_bus(folder: &TestFolder) -> [Address; 3] {
    let folder = folder.0.display();
    [
        format!("unix:path={folder}/missing"),
        format!("unixexec:path=/usr/bin/touch,argv1={folder}/made"),
        "tcp:host=127.0.0.1,port=9".to_owned(),
    ]
    .map(|address| Address::from_str(&address).expect("the address parses"))
}

/// The names of this process's threads, as Linux keeps them: 15 bytes of each.
pub(crate) fn thread_names() -> Vec<String> {
    std::fs::read_dir("/proc/self/task")
        .expect("Linux lists the threads")
        .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
        .map(|name| name.trim_end().to_owned())
        .collect()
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
