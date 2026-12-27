//! The connection on a private bus and with none. The tests that need `dbus-daemon` are ignored by
//! default; run all on Linux with `cargo test -p framebind-portal -- --include-ignored`.
#![cfg(target_os = "linux")]

mod fixture;

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use fixture::{
    Peer, PortalService, Relay, SilentBus, TestBus, TestFolder, addresses_of_no_bus, bounded,
    is_alone, is_thread_of_zbus, open_sockets, sleeps_of_others, thread_names, wait_closed,
};
use framebind_portal::{
    AppIdError, Bus, PORTAL, PORTAL_PATH, app_id, block_on, connect, connect_without_portal, drive,
    end_connection, error_name, portal_object, register, set_app_id, wait_for_app_id, within,
};
use futures_lite::{FutureExt, StreamExt, future};

const INTERFACE: &str = "org.example.Interface";

#[test]
fn no_bus_gives_no_connection() {
    let folder = TestFolder::new("no-bus");
    for address in addresses_of_no_bus(&folder) {
        let shown = address.to_string();
        assert!(bounded(connect(&Bus::At(address))).is_none(), "{shown}");
    }
    assert!(!folder.0.join("made").exists(), "no program runs");
}

/// The number of a bus in its address holds for that bus alone.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn another_bus_at_the_address_is_not_used() {
    let bus = TestBus::start();
    let other = TestBus::start();
    let guid = other
        .address
        .guid()
        .expect("the daemon gives it")
        .to_string();
    let address = format!("{},guid={guid}", bus.lasting_address());
    let address = address.parse().expect("the address parses");
    assert!(bounded(connect(&Bus::At(address))).is_none());
    assert!(Peer::join(&bus).count_connections() > 0);
}

/// Asks the bus behind `address` something; whether it answered.
fn is_answered(address: &zbus::Address) -> bool {
    let Some(connection) = bounded(connect(&Bus::At(address.clone()))) else {
        return false;
    };
    let ask = async {
        let bus = zbus::fdo::DBusProxy::new(&connection).await?;
        zbus::Result::Ok(bus.get_id().await?)
    };
    let answered = bounded(ask.or(drive(&connection))).is_ok();
    bounded(end_connection(connection));
    answered
}

/// `xdg-dbus-proxy` before 0.1.6 closes the connection of a client that does not wait for the answer.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn the_greeting_waits_for_the_bus() {
    let bus = TestBus::start();
    assert!(is_answered(&Relay::strict(&bus).address));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_bus_at_an_abstract_address_is_used() {
    let bus = TestBus::start();
    assert!(is_answered(&Relay::abstract_one(&bus).address));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_connection_that_ends_within_a_message_ends_its_streams() {
    let bus = TestBus::start();
    let relay = Relay::before(&bus);
    let connection = bounded(connect(&Bus::At(relay.address.clone()))).expect("the bus takes it");
    let listen = async {
        let object = portal_object(&connection, PORTAL_PATH, INTERFACE).await?;
        object.receive_signal("Signal").await.ok()
    };
    let mut signals = bounded(listen.or(drive(&connection))).expect("the bus answers");
    let message = fixture::raw_signal(0, PORTAL_PATH, &[(2, INTERFACE), (3, "Signal")]);
    relay.pass_on(&message[..message.len() / 2]);
    relay.cut();
    assert!(bounded(signals.next().or(drive(&connection))).is_none());
    drop(signals);
    bounded(end_connection(connection));
}

/// The kernel turns a connect away while the queue is full, and `connect` asks again.
#[test]
fn a_bus_with_a_full_queue_is_waited_for() {
    let folder = TestFolder::new("full");
    let path = folder.0.join("bus");
    let listener = std::os::unix::net::UnixListener::bind(&path).expect("the socket binds");
    rustix::net::listen(&listener, 0).expect("a queue for one");
    let first = std::os::unix::net::UnixStream::connect(&path).expect("it has room for one");
    let address = format!("unix:path={}", path.display());
    let bus = Bus::At(address.parse().expect("the address parses"));
    let connecting = thread::spawn(move || block_on(within(5_000, connect(&bus))));
    // It is turned away several times by then.
    thread::sleep(Duration::from_millis(100));
    drop(listener.accept().expect("the first"));
    let (second, _) = listener.accept().expect("the one that waited");
    drop((first, second));
    let connected = connecting.join().expect("no panic");
    assert!(matches!(connected, Some(None)), "this is no bus");
}

#[test]
fn a_step_ends_at_its_bound() {
    // On a thread of its own: `bounded` ends by the same bound.
    let (ended_to, ended) = mpsc::channel();
    thread::spawn(move || {
        let begun = Instant::now();
        let step = block_on(within(100, future::pending::<()>()));
        let _ = ended_to.send((step, begun.elapsed()));
    });
    let (step, took) = ended.recv_timeout(fixture::LONG).expect("the step ends");
    assert_eq!(step, None);
    assert!(took >= Duration::from_millis(100));
    assert_eq!(bounded(within(100, async { 7 })), Some(7));
}

#[test]
fn a_connection_dropped_half_way_is_closed() {
    let bus = SilentBus::new();
    let connected = bounded(within(100, connect(&Bus::At(bus.address.clone()))));
    assert!(connected.is_none());
    wait_closed(bus.wait_taken());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_object_hears_the_portal_only() {
    let bus = TestBus::start();
    let portal = PortalService::serve(&bus.address, async |_, _| {});
    let peer = Peer::join(&bus);
    let connection = bounded(connect(&bus.bus())).expect("the bus takes it");
    let heard = async {
        let object = portal_object(&connection, PORTAL_PATH, INTERFACE).await?;
        assert_eq!(object.destination().as_str(), PORTAL);
        let mut signals = object.receive_signal("Signal").await.ok()?;
        for (sender, value) in [(peer.connection(), 1_u32), (portal.connection(), 2)] {
            sender
                .emit_signal(None::<&str>, PORTAL_PATH, INTERFACE, "Signal", &value)
                .await
                .ok()?;
        }
        signals.next().await?.body().deserialize::<u32>().ok()
    };
    let heard = bounded(heard.or(drive(&connection)));
    bounded(end_connection(connection));
    assert_eq!(heard, Some(2));
}

/// One use of a connection that listens, up to its end. With `freeze` the bus stops answering
/// before that.
fn listen_and_end(bus: &TestBus, freeze: bool) {
    let connection = bounded(connect(&bus.bus())).expect("the bus takes it");
    let listen = async {
        let object = portal_object(&connection, PORTAL_PATH, INTERFACE).await?;
        let signals = object.receive_signal("Signal").await.ok()?;
        let owners = object.receive_owner_changed().await.ok()?;
        if freeze {
            bus.freeze();
        }
        drop((signals, owners));
        Some(())
    };
    let listened = bounded(listen.or(drive(&connection)));
    assert_eq!(listened, Some(()));
    bounded(end_connection(connection));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_ended_connection_leaves_nothing() {
    if !is_alone("an_ended_connection_leaves_nothing") {
        return;
    }
    let bus = TestBus::start();
    let peer = Peer::join(&bus);
    let (sockets, connections) = (open_sockets(), peer.count_connections());
    for _ in 0..10 {
        listen_and_end(&bus, false);
    }
    assert_eq!(open_sockets(), sockets);
    let begun = Instant::now();
    while peer.count_connections() > connections {
        assert!(begun.elapsed() < fixture::LONG, "a connection stays");
    }
    for name in thread_names() {
        assert!(!is_thread_of_zbus(&name), "a thread of zbus's: {name}");
    }
    let begun = Instant::now();
    listen_and_end(&bus, true);
    assert_eq!(open_sockets(), sockets, "nor with a bus that stopped");
    assert!(begun.elapsed() < Duration::from_millis(500), "by its close");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_dropped_connection_leaves_nothing() {
    if !is_alone("a_dropped_connection_leaves_nothing") {
        return;
    }
    let bus = TestBus::start();
    let peer = Peer::join(&bus);
    let (sockets, connections) = (open_sockets(), peer.count_connections());
    let connection = bounded(connect(&bus.bus())).expect("the bus takes it");
    let listen = async {
        let object = portal_object(&connection, PORTAL_PATH, INTERFACE).await?;
        object.receive_signal("Signal").await.ok()
    };
    let mut signals = bounded(listen.or(drive(&connection))).expect("the bus answers");
    drop(connection);
    assert!(bounded(signals.next()).is_none(), "the stream has ended");
    drop(signals);
    assert_eq!(open_sockets(), sockets);
    let begun = Instant::now();
    while peer.count_connections() > connections {
        assert!(begun.elapsed() < fixture::LONG, "the connection stays");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_connection_that_nobody_drives_does_nothing() {
    let bus = TestBus::start();
    let portal = PortalService::serve(&bus.address, async |_, _| {});
    let connection = bounded(connect(&bus.bus())).expect("the bus takes it");
    let listen = async {
        let object = portal_object(&connection, PORTAL_PATH, INTERFACE).await?;
        object.receive_signal("Signal").await.ok()
    };
    let mut signals = bounded(listen.or(drive(&connection))).expect("the bus answers");
    let sent =
        portal
            .connection()
            .emit_signal(None::<&str>, PORTAL_PATH, INTERFACE, "Signal", &1_u32);
    bounded(sent).expect("it is sent");
    // Long enough for a thread that reads the socket to have done so.
    thread::sleep(Duration::from_millis(300));
    let unread = block_on(future::poll_once(signals.next()));
    assert!(unread.is_none(), "something read the socket");
    let read = bounded(signals.next().or(drive(&connection))).expect("it was kept");
    assert_eq!(read.body().deserialize::<u32>().ok(), Some(1));
    drop(signals);
    bounded(end_connection(connection));
}

/// A connection that a thread drives, as the host's, and one that is held, as a live update's.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_quiet_connection_wakes_no_thread() {
    if !is_alone("a_quiet_connection_wakes_no_thread") {
        return;
    }
    let bus = TestBus::start();
    let held = bounded(connect(&bus.bus())).expect("the bus takes it");
    let driven = bounded(connect(&bus.bus())).expect("the bus takes it");
    let (listening_to, listening) = mpsc::channel();
    thread::spawn(move || {
        let listen = async {
            let object = portal_object(&driven, PORTAL_PATH, INTERFACE).await?;
            let mut signals = object.receive_signal("Signal").await.ok()?;
            let _ = listening_to.send(());
            signals.next().await
        };
        block_on(listen.or(drive(&driven)))
    });
    listening
        .recv_timeout(fixture::LONG)
        .expect("the thread listens");
    // An idle thread of a pool may end in this time.
    thread::sleep(Duration::from_millis(1_000));
    let names = thread_names();
    let before = sleeps_of_others();
    thread::sleep(Duration::from_millis(2_000));
    assert_eq!(sleeps_of_others(), before, "one of {names:?} woke");
    bounded(end_connection(held));
}

/// `zbus` gives the errors of D-Bus itself in another variant than all others.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_answered_error_has_its_name() {
    let bus = TestBus::start();
    for name in [
        "org.freedesktop.DBus.Error.UnknownMethod",
        "org.freedesktop.DBus.Error.NoReply",
        "org.freedesktop.DBus.Error.Spawn.ExecFailed",
        "org.freedesktop.systemd1.NoSuchUnit",
        "org.freedesktop.portal.Error.NotAllowed",
    ] {
        let (_portal, _called) = registry(&bus, Some(name));
        let peer = Peer::join(&bus);
        let ask = async {
            let object = portal_object(peer.connection(), PORTAL_PATH, INTERFACE).await;
            Ok(object.expect("an object").call_method("Method", &()).await)
        };
        let error = peer.run(ask).expect_err("the portal refuses");
        assert_eq!(error_name(&error).as_deref(), Some(name));
    }
    assert!(error_name(&zbus::Error::InvalidReply).is_none());
}

/// The calls a portal got: who called, the interface, and the id of a registration.
type Calls = mpsc::Receiver<(String, String, Option<String>)>;

/// A portal that answers each call as `answer_error` says: with nothing in it, or an error.
fn registry(bus: &TestBus, answer_error: Option<&'static str>) -> (PortalService, Calls) {
    let (called_to, called) = mpsc::channel();
    let portal = PortalService::serve(&bus.address, async move |connection, message| {
        let header = message.header();
        let text = |name: Option<String>| name.expect("a call names it");
        let body = message.body();
        let id = body.deserialize::<(String, Options<'_>)>();
        let _ = called_to.send((
            text(header.sender().map(ToString::to_string)),
            text(header.interface().map(ToString::to_string)),
            id.ok().map(|(id, _)| id),
        ));
        let _ = match answer_error {
            None => connection.reply(&header, &()).await,
            Some(name) => connection.reply_error(&header, name, &"no").await,
        };
    });
    (portal, called)
}

type Options<'a> = std::collections::HashMap<String, zbus::Variant<'a>>;

const REGISTRY: &str = "org.freedesktop.host.portal.Registry";

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_connection_tells_the_app_id_first() {
    if !is_alone("a_connection_tells_the_app_id_first") {
        return;
    }
    let bus = TestBus::start();
    for (answer_error, sets) in [
        (None, false),
        (None, true),
        (Some("org.freedesktop.DBus.Error.UnknownInterface"), true),
        (Some("org.freedesktop.portal.Error.Failed"), true),
    ] {
        if sets && app_id().is_none() {
            assert_eq!(set_app_id("app"), Err(AppIdError::Invalid));
            assert_eq!(set_app_id("org.example.App"), Ok(()));
            assert_eq!(set_app_id("org.example.App"), Err(AppIdError::AlreadySet));
            assert_eq!(app_id(), Some("org.example.App"));
        }
        // After the portal is on the bus, whose own connection names the app too.
        let (_portal, called) = registry(&bus, answer_error);
        let connection = bounded(connect(&bus.bus())).expect("an error of the registry's is none");
        let own = connection
            .unique_name()
            .expect("the bus named it")
            .to_string();
        let ask = async {
            let object = portal_object(&connection, PORTAL_PATH, INTERFACE).await?;
            object.call_method("Method", &()).await.ok()
        };
        bounded(async { ask.await.is_some() }.or(drive(&connection)));
        if sets {
            bounded(register(&connection));
        }
        let named = Some("org.example.App".to_owned());
        let registered = (own.clone(), REGISTRY.to_owned(), named);
        let asked = (own, INTERFACE.to_owned(), None);
        let calls: Vec<_> = called.try_iter().collect();
        if sets {
            assert_eq!(calls, [registered.clone(), asked, registered]);
        } else {
            assert_eq!(calls, [asked], "with no id nothing is sent");
        }
        bounded(end_connection(connection));
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_connection_without_portal_tells_it_nothing() {
    if !is_alone("a_connection_without_portal_tells_it_nothing") {
        return;
    }
    set_app_id("org.example.App").expect("the first");
    let bus = TestBus::start();
    let (_portal, called) = registry(&bus, None);
    let connection = bounded(connect_without_portal(&bus.bus())).expect("the bus takes it");
    // The portal has seen all that was sent before this one.
    let ask = async {
        let object = portal_object(&connection, PORTAL_PATH, INTERFACE).await?;
        object.call_method("Method", &()).await.ok()
    };
    assert!(bounded(
        async { ask.await.is_some() }.or(drive(&connection))
    ));
    let calls: Vec<_> = called
        .try_iter()
        .map(|(_, interface, _)| interface)
        .collect();
    assert_eq!(calls, [INTERFACE]);
    bounded(end_connection(connection));
}

#[test]
fn the_app_id_is_waited_for() {
    if !is_alone("the_app_id_is_waited_for") {
        return;
    }
    let (told_to, told) = mpsc::channel();
    let wait = |told_to: mpsc::Sender<Option<&'static str>>| {
        thread::spawn(move || {
            assert_eq!(
                bounded(within(100, wait_for_app_id())),
                None,
                "there is none"
            );
            let _ = told_to.send(None);
            let _ = told_to.send(Some(bounded(wait_for_app_id())));
        })
    };
    let waits = [wait(told_to.clone()), wait(told_to)];
    for _ in &waits {
        assert_eq!(told.recv_timeout(fixture::LONG), Ok(None));
    }
    // Both can be waiting again by now; one that is not finds the id at its first look.
    thread::sleep(Duration::from_millis(100));
    set_app_id("org.example.App").expect("the first");
    for _ in &waits {
        assert_eq!(
            told.recv_timeout(Duration::from_secs(5)),
            Ok(Some("org.example.App"))
        );
    }
    assert_eq!(bounded(wait_for_app_id()), "org.example.App");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_silent_registry_is_not_waited_for() {
    if !is_alone("a_silent_registry_is_not_waited_for") {
        return;
    }
    let bus = TestBus::start();
    let _portal = PortalService::serve(&bus.address, async |_, _| {});
    set_app_id("org.example.App").expect("the first");
    let begun = Instant::now();
    let connection = bounded(connect(&bus.bus())).expect("it goes on without an answer");
    assert!(begun.elapsed() < Duration::from_millis(2_000), "its bound");
    bounded(end_connection(connection));
}
