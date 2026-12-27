//! A message whose header has something that `zbus` does not know leaves the connection as it is
//! (RUSTSEC-2026-0724): `zbus` before 6.9.0 stopped reading for good, so one message of any program
//! on the bus made the host deaf to the session's lock.
#![cfg(target_os = "linux")]

mod fixture;

use std::io::IoSlice;
use std::mem::MaybeUninit;
use std::os::fd::AsFd;

use fixture::{
    PortalService, RawPeer, Relay, TestBus, UNKNOWN_FIELD, UNKNOWN_FLAG, bounded, raw_signal,
};
use framebind_portal::{Bus, PORTAL_PATH, connect, drive, end_connection, portal_object};
use futures_lite::{FutureExt, StreamExt};
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags};

const INTERFACE: &str = "org.example.Interface";
/// The codes of the header fields that a signal needs, and of the two that name its ends.
const INTERFACE_FIELD: u8 = 2;
const MEMBER_FIELD: u8 = 3;
const DESTINATION_FIELD: u8 = 6;
const SENDER_FIELD: u8 = 7;

/// Listens to the portal on the bus at `address`, has `disturb` act on the connection of the given
/// name, and says whether the portal's next signal still arrives, and an answer after it.
fn still_reads(bus: &TestBus, connect_to: Bus, disturb: impl FnOnce(&str)) -> bool {
    let portal = PortalService::serve(&bus.address, async |connection, message| {
        let _ = connection.reply(&message.header(), &7_u32).await;
    });
    let connection = bounded(connect(&connect_to)).expect("the bus takes it");
    let heard = async {
        let object = portal_object(&connection, PORTAL_PATH, INTERFACE).await?;
        let mut signals = object.receive_signal("Signal").await.ok()?;
        disturb(connection.unique_name()?.as_str());
        portal
            .connection()
            .emit_signal(None::<&str>, PORTAL_PATH, INTERFACE, "Signal", &2_u32)
            .await
            .ok()?;
        let signal = signals.next().await?.body().deserialize::<u32>().ok()?;
        let answer = object.call_method("Method", &()).await.ok()?;
        Some((signal, answer.body().deserialize::<u32>().ok()?))
    };
    let heard = bounded(heard.or(drive(&connection)));
    bounded(end_connection(connection));
    heard == Some((2, 7))
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_unknown_header_field_does_not_end_the_reading() {
    let bus = TestBus::start();
    let relay = Relay::before(&bus);
    let at_relay = Bus::At(relay.address.clone());
    assert!(still_reads(&bus, at_relay, |own_name| {
        let fields = [
            (INTERFACE_FIELD, INTERFACE),
            (MEMBER_FIELD, "Odd"),
            (DESTINATION_FIELD, own_name),
            (SENDER_FIELD, ":1.99"),
            (UNKNOWN_FIELD, "of a later version"),
        ];
        relay.pass_on(&raw_signal(0, PORTAL_PATH, &fields));
    }));
}

/// The way of a real program: `dbus-daemon` passes the flag on.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn another_programs_unknown_flag_does_not_end_the_reading() {
    let bus = TestBus::start();
    assert!(still_reads(&bus, bus.bus(), |own_name| {
        let fields = [
            (INTERFACE_FIELD, INTERFACE),
            (MEMBER_FIELD, "Odd"),
            (DESTINATION_FIELD, own_name),
        ];
        let program = RawPeer::join(&bus);
        program.send(&raw_signal(UNKNOWN_FLAG, PORTAL_PATH, &fields));
        program.wait_for_bus();
    }));
}

/// The same with the field. What this `dbus-daemon` does with it is its own affair: 1.13 and later
/// leave it out, so the relay above has to show the flaw.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn another_programs_unknown_field_does_not_end_the_reading() {
    let bus = TestBus::start();
    assert!(still_reads(&bus, bus.bus(), |own_name| {
        let fields = [
            (INTERFACE_FIELD, INTERFACE),
            (MEMBER_FIELD, "Odd"),
            (DESTINATION_FIELD, own_name),
            (UNKNOWN_FIELD, "of a later version"),
        ];
        let program = RawPeer::join(&bus);
        program.send(&raw_signal(0, PORTAL_PATH, &fields));
        program.wait_for_bus();
    }));
}

/// `zbus` 6.9.0 still stops reading at a message of a type that D-Bus does not have. No program can send
/// one through a bus: this `dbus-daemon` refuses it, and so does `dbus-broker` (`driver_dispatch_internal`).
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_message_of_an_unknown_type_does_not_arrive() {
    let bus = TestBus::start();
    assert!(still_reads(&bus, bus.bus(), |own_name| {
        let fields = [
            (INTERFACE_FIELD, INTERFACE),
            (MEMBER_FIELD, "Odd"),
            (DESTINATION_FIELD, own_name),
        ];
        const UNKNOWN_TYPE: u8 = 5;
        let mut message = raw_signal(0, PORTAL_PATH, &fields);
        message[1] = UNKNOWN_TYPE;
        let program = RawPeer::join(&bus);
        program.send(&message);
        program.wait_for_bus();
    }));
}

/// `zbus` would stop reading at a message with a file descriptor, since the socket takes none. The bus
/// gives none to a program that did not ask for them.
#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_message_with_a_file_descriptor_does_not_arrive() {
    let bus = TestBus::start();
    assert!(still_reads(&bus, bus.bus(), |own_name| {
        let fields = [
            (INTERFACE_FIELD, INTERFACE),
            (MEMBER_FIELD, "Odd"),
            (DESTINATION_FIELD, own_name),
        ];
        let message = with_one_descriptor(raw_signal(0, PORTAL_PATH, &fields));
        let program = RawPeer::with_descriptors(&bus);
        let file = std::fs::File::open("/dev/null").expect("Linux has it");
        let files = [file.as_fd()];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut along = SendAncillaryBuffer::new(&mut space);
        assert!(along.push(SendAncillaryMessage::ScmRights(&files)));
        let parts = [IoSlice::new(&message)];
        let sent = rustix::net::sendmsg(program.socket(), &parts, &mut along, SendFlags::empty());
        assert_eq!(sent, Ok(message.len()));
        program.wait_for_bus();
    }));
}

/// `message` with the header field that counts its file descriptors.
fn with_one_descriptor(mut message: Vec<u8>) -> Vec<u8> {
    const FIELDS_LEN: std::ops::Range<usize> = 12..16;
    const FIELDS_START: usize = 16;
    const UNIX_FDS_FIELD: u8 = 9;
    // The message is padded to 8 already, which is where the next field begins.
    message.extend([UNIX_FDS_FIELD, 1, b'u', 0, 1, 0, 0, 0]);
    let len = u32::try_from(message.len() - FIELDS_START).expect("short");
    message[FIELDS_LEN].copy_from_slice(&len.to_le_bytes());
    message
}
