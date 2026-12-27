//! Who has the app's name on the bus, and what a call there reaches.

use std::sync::{Mutex, mpsc};
use std::time::Instant;

use framebind_core::plugin::{HalfEvents, PlatformHalf};
use framebind_portal::{MAX_ACTIVATION_TOKEN_BYTES, keep_activation_token, take_activation_token};
use zbus::fdo::{DBusProxy, RequestNameFlags};
use zbus::message::Flags;
use zbus::names::WellKnownName;

use super::super::MAX_RETURNS;
use super::super::line::{BUS, BUS_PATH, MIN_TAP_INTERVAL_MS};
use super::fixture::{LONG, RawPeer, is_alone, lock};
use super::*;

fn app_name() -> WellKnownName<'static> {
    WellKnownName::try_from(APP_ID).expect("a name")
}

/// Sends a tap whose caller asks for no answer.
fn send_tap(desktop: &Peer, id: u32, place: u32) {
    let call = Message::method_call(object_path(APP_ID), "ActivateAction")
        .and_then(|call| call.destination(APP_ID)?.interface(APPLICATION))
        .and_then(|call| call.with_flags(Flags::NoReplyExpected))
        .and_then(|call| call.build(&tap_body(ACTION, (id, place))));
    let call = call.expect("a call");
    desktop.run(desktop.connection().send(&call));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_tap_reaches_a_running_app() {
    let bus = startable_bus();
    let desktop = Peer::join(&bus);
    let driver = driver(&bus);
    let log = driver.listen();
    driver.wait_for_hooks();
    assert!(tells(&driver));
    let refused = tap_body("quit", (1_u32, 2_u32));
    let refused = call_app(desktop.connection(), APP_ID, &refused);
    assert!(matches!(refused, Err(zbus::Error::MethodError(..))));
    assert!(!tap(&desktop, 24, 0), "nor an id that is none");
    assert!(tap(&desktop, 23, 9));
    assert_eq!(log.wait_next(), told(23, 9), "the first that it hears of");
    assert!(log.take().is_empty());
}

/// The program that the bus starts never takes the name, so the bus holds the call until the half
/// does.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_call_waits_for_the_name() {
    let bus = TestBus::that_starts_for(APP_ID, |_| {
        "/usr/bin/setpriv --pdeathsig KILL /bin/sleep 60".to_owned()
    });
    let desktop = Peer::join(&bus);
    send_tap(&desktop, 5, 6);
    desktop.wait_for_bus();
    let driver = driver(&bus);
    let log = driver.listen();
    assert_eq!(log.wait_next(), told(5, 6));
    driver.unlisten();
    assert!(driver.listen().take().is_empty(), "it is told once");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_second_copy_waits_for_the_name() {
    let bus = startable_bus();
    let desktop = Peer::join(&bus);
    let (first, second) = (driver(&bus), driver(&bus));
    let first_log = first.listen();
    assert!(tells_once_listening(&first));
    let second_log = second.listen();
    assert!(!tells_once_listening(&second));
    assert!(tap(&desktop, 1, 1));
    assert_eq!(first_log.wait_next(), told(1, 1));

    first.close();
    let begun = Instant::now();
    while !tells(&second) {
        assert!(begun.elapsed() < LONG, "the name is free");
    }
    assert!(tap(&desktop, 2, 2));
    assert_eq!(second_log.wait_next(), told(2, 2), "and nothing before it");
}

fn tells_once_listening(driver: &App) -> bool {
    driver.wait_for_hooks();
    tells(driver)
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn nobody_takes_the_name_away() {
    let bus = startable_bus();
    let other = Peer::join(&bus);
    let driver = driver(&bus);
    let log = driver.listen();
    assert!(tells_once_listening(&driver));
    let asked = other.connection().request_name_with_flags(
        APP_ID,
        RequestNameFlags::ReplaceExisting | RequestNameFlags::DoNotQueue,
    );
    assert!(bounded(asked.or(drive(other.connection()))).is_err());
    assert!(tap(&other, 1, 2));
    assert_eq!(log.wait_next(), told(1, 2));
}

/// The bus alone says who has a name. Another program can send a signal of the same form.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_false_word_about_the_name_counts_for_nothing() {
    let bus = startable_bus();
    let other = Peer::join(&bus);
    other.run(async { other.connection().request_name(APP_ID).await });
    let driver = driver(&bus);
    let _log = driver.listen();
    assert!(!tells_once_listening(&driver));
    let owners = other.run(async {
        let bus = DBusProxy::new(other.connection()).await?;
        Ok(bus.list_queued_owners(app_name()).await?)
    });
    let own = owners.last().expect("the half waits").to_string();
    assert_ne!(
        Some(own.as_str()),
        other.connection().unique_name().map(|name| name.as_str())
    );
    other.run(async {
        let to = Some(own.as_str());
        let connection = other.connection();
        connection
            .emit_signal(to, BUS_PATH, BUS, "NameAcquired", &APP_ID)
            .await
    });
    // An answer to a call behind it says that the half read it.
    let nothing = Along::new();
    let call = other.connection().call_method(
        Some(own.as_str()),
        object_path(APP_ID),
        Some(APPLICATION),
        "Activate",
        &nothing,
    );
    bounded(call.or(drive(other.connection()))).expect("it answers");
    assert!(!tells(&driver));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_flood_keeps_one_tap() {
    const CALLS: u32 = 5_000;
    let bus = startable_bus();
    let desktop = Peer::join(&bus);
    let driver = driver(&bus);
    let log = driver.listen();
    assert!(tells_once_listening(&driver));
    let begun = Instant::now();
    for place in 1..=CALLS {
        send_tap(&desktop, 1, place);
    }
    let mut events = 1;
    while log.wait_next() != told(1, CALLS) {
        events += 1;
    }
    let intervals = begun.elapsed().as_millis() / u128::from(MIN_TAP_INTERVAL_MS);
    assert!(events <= intervals + 2, "{events} in {intervals} intervals");
    assert!(log.take().is_empty(), "the newest is the last");
}

/// A tap that came too soon after another one is not lost with the listener.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_waiting_tap_is_kept_for_the_next_listener() {
    let bus = startable_bus();
    let desktop = Peer::join(&bus);
    let driver = driver(&bus);
    let log = driver.listen();
    assert!(tells_once_listening(&driver));
    assert!(tap(&desktop, 1, 1));
    assert!(tap(&desktop, 2, 2));
    driver.unlisten();
    driver.wait_for_hooks();
    let mut events = log.take();
    if events.last() != Some(&told(2, 2)) {
        events.push(driver.listen().wait_next());
    }
    assert_eq!(events, [told(1, 1), told(2, 2)]);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_token_is_kept_for_the_window() {
    if !is_alone("taps::tests::names::a_token_is_kept_for_the_window") {
        return;
    }
    let bus = startable_bus();
    let desktop = Peer::join(&bus);
    let driver = driver(&bus);
    let log = driver.listen();
    assert!(tells_once_listening(&driver));
    let tap_with = |action: &'static str, place: u32, token: &str| {
        let along = Along::from([("activation-token", Value::from(token.to_owned()))]);
        let body = (action, vec![Value::from((1_u32, place))], along);
        call_app(desktop.connection(), APP_ID, &body).is_ok()
    };
    assert!(tap_with(ACTION, 1, "a-token"));
    assert_eq!(log.wait_next(), told(1, 1));
    assert_eq!(take_activation_token().as_deref(), Some("a-token"));
    assert_eq!(take_activation_token(), None, "once");
    for token in [
        "t".repeat(MAX_ACTIVATION_TOKEN_BYTES + 1),
        "a\nb".to_owned(),
    ] {
        assert!(tap_with(ACTION, 2, &token), "the tap counts");
        assert_eq!(log.wait_next(), told(1, 2));
        assert_eq!(take_activation_token(), None);
    }
    assert!(keep_activation_token("earlier"));
    assert!(!tap_with("quit", 3, "of a refused call"));
    let along = Along::from([("activation-token", Value::from("of an Activate"))]);
    let call = desktop.connection().call_method(
        Some(APP_ID),
        object_path(APP_ID),
        Some(APPLICATION),
        "Activate",
        &along,
    );
    bounded(call.or(drive(desktop.connection()))).expect("it answers");
    assert_eq!(take_activation_token().as_deref(), Some("earlier"));
}

/// The tap wakes the host, which looks for the token then.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_token_is_there_when_the_tap_is_told() {
    if !is_alone("taps::tests::names::a_token_is_there_when_the_tap_is_told") {
        return;
    }
    let bus = startable_bus();
    let caller = Peer::join(&bus);
    let (token_to, tokens) = mpsc::channel();
    let token_to = Mutex::new(token_to);
    let engine = NoticeEngine::new(|sink| {
        let on_bus = desktop(bus.bus(), "app");
        let taps = Taps::on(bus.bus(), Some(APP_ID), 1_000, false, sink);
        PortalSurface::over(notices(on_bus, "test", drop_panic_payload), taps)
    });
    engine.listen(HalfEvents::new(Arc::new(move |_, _| {
        let _ = lock(&token_to).send(take_activation_token());
    })));
    let along = Along::from([("activation-token", Value::from("a-token"))]);
    let body = (ACTION, vec![Value::from((1_u32, 1_u32))], along);
    let begun = Instant::now();
    while call_app(caller.connection(), APP_ID, &body).is_err() {
        assert!(begun.elapsed() < LONG, "the app takes its name");
    }
    let found = tokens.recv_timeout(LONG).expect("the tap is told");
    assert_eq!(found.as_deref(), Some("a-token"));
}

/// A flag that the bus passes on and `zbus` does not know ends the reader of the connection.
fn end_the_reader(peer: &RawPeer, owner: &str) {
    let call = Message::method_call(object_path(APP_ID), "ActivateAction")
        .and_then(|call| call.destination(owner.to_owned())?.interface(APPLICATION))
        .and_then(|call| call.build(&()));
    let mut bytes = call.expect("a call").data().to_vec();
    // The third byte of a message holds its flags. The first is for no answer.
    bytes[2] = 0x1 | 0x8;
    peer.send(&bytes);
}

/// Any program can do it, so it is no reason to stop listening for good.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_message_that_ends_the_connection_ends_no_listen() {
    let bus = startable_bus();
    let desktop = Peer::join(&bus);
    let sender = RawPeer::join(&bus);
    let driver = driver_at(&bus.address, 5);
    let log = driver.listen();
    assert!(tells_once_listening(&driver));
    let owner = || {
        desktop.run(async {
            let bus = DBusProxy::new(desktop.connection()).await?;
            Ok(bus.get_name_owner(app_name().into()).await.ok())
        })
    };
    for _ in 0..3 * MAX_RETURNS {
        let begun = Instant::now();
        let before = loop {
            if let Some(owner) = owner() {
                break owner;
            }
            assert!(begun.elapsed() < LONG, "the app takes its name again");
        };
        end_the_reader(&sender, before.as_str());
        while owner().is_some_and(|now| now == before) {
            assert!(begun.elapsed() < LONG, "the message ends the connection");
        }
    }
    let begun = Instant::now();
    while !tap(&desktop, 1, 2) {
        assert!(begun.elapsed() < LONG, "the app is still there");
    }
    assert_eq!(log.wait_next(), told(1, 2));
}
