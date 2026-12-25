//! The connection on a private bus and with none. The tests that need `dbus-daemon` are ignored by
//! default; run all on Linux with `cargo test -p framebind-portal -- --include-ignored`.
#![cfg(target_os = "linux")]

mod fixture;

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use fixture::{
    Peer, PortalService, SilentBus, TestBus, TestFolder, addresses_of_no_bus, bounded, is_alone,
    open_sockets, thread_names, wait_closed,
};
use framebind_portal::{
    Bus, PORTAL, PORTAL_PATH, connect, drive, end_connection, portal_object, within,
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

#[test]
fn a_step_ends_at_its_bound() {
    // On a thread of its own: `bounded` ends by the same bound.
    let (ended_to, ended) = mpsc::channel();
    thread::spawn(move || {
        let begun = Instant::now();
        let step = zbus::block_on(within(100, future::pending::<()>()));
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
        assert!(!name.starts_with("zbus"), "an executor of zbus's: {name}");
    }
    let begun = Instant::now();
    listen_and_end(&bus, true);
    assert_eq!(open_sockets(), sockets, "nor with a bus that stopped");
    assert!(begun.elapsed() < Duration::from_millis(500), "by its close");
}
