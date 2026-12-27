//! `on_tap`: what reaches the app, and what does not.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::plugin::Outgoing;

use crate::{CHANNEL, NotificationId, Place, Tap, on_tap, wire};

use super::{Phone, screen};

type Taps = Rc<RefCell<Vec<Tap>>>;

/// An app that listens, and the taps it was told.
fn listening() -> (Phone, Taps) {
    let mut phone = Phone::new();
    let taps = listen(&mut phone);
    (phone, taps)
}

fn listen(phone: &mut Phone) -> Taps {
    let taps = Taps::default();
    let keep = Rc::clone(&taps);
    phone.update(|| on_tap(move |tap| keep.borrow_mut().push(tap)));
    taps
}

/// The platform half sends an event. Whether anybody listens.
fn emit(phone: &mut Phone, event: u32, payload: &[u8]) -> bool {
    let bridge = phone.app.app().plugin_bridge();
    let is_heard = bridge.event(CHANNEL.name(), event, payload.to_vec());
    phone.deliver();
    is_heard
}

const VALID: [u8; 9] = [1, 3, 0, 0, 0, 2, 1, 0, 0];

fn tap() -> Tap {
    Tap::new(NotificationId::new(3), Place::new(258))
}

#[test]
fn a_tap_gives_two_numbers() {
    let (mut phone, taps) = listening();
    emit(&mut phone, wire::TAPPED, &VALID);
    assert_eq!(*taps.borrow(), [tap()]);
}

#[test]
fn a_tap_of_another_length_is_dropped() {
    let (mut phone, taps) = listening();
    for len in 0..VALID.len() {
        assert!(emit(&mut phone, wire::TAPPED, &VALID[..len]));
    }
    let mut long = VALID.to_vec();
    long.push(0);
    assert!(emit(&mut phone, wire::TAPPED, &long));
    assert_eq!(*taps.borrow(), []);
    emit(&mut phone, wire::TAPPED, &VALID);
    assert_eq!(*taps.borrow(), [tap()], "the next one arrives");
}

#[test]
fn a_tap_with_an_id_past_23_is_dropped() {
    let (mut phone, taps) = listening();
    for id in [24, 256, u32::MAX] {
        let mut payload = VALID;
        payload[1..5].copy_from_slice(&u32::to_le_bytes(id));
        assert!(emit(&mut phone, wire::TAPPED, &payload));
    }
    assert_eq!(*taps.borrow(), []);
}

#[test]
fn a_tap_of_another_version_is_dropped() {
    let (mut phone, taps) = listening();
    for version in [0, 2, 255] {
        let mut payload = VALID;
        payload[0] = version;
        assert!(emit(&mut phone, wire::TAPPED, &payload));
    }
    assert_eq!(*taps.borrow(), []);
}

#[test]
fn every_listener_hears_a_tap() {
    let (mut phone, first) = listening();
    let second = listen(&mut phone);
    emit(&mut phone, wire::TAPPED, &VALID);
    assert_eq!(
        (&*first.borrow(), &*second.borrow()),
        (&vec![tap()], &vec![tap()])
    );
}

#[test]
fn another_event_is_no_tap() {
    let (mut phone, taps) = listening();
    assert!(emit(&mut phone, wire::TAPPED + 1, &VALID));
    assert_eq!(*taps.borrow(), []);
}

#[test]
fn the_half_keeps_a_tap_before_the_listener() {
    let mut phone = Phone::new();
    assert!(
        !emit(&mut phone, wire::TAPPED, &VALID),
        "nobody listens, which tells the half to keep the tap"
    );
    let taps = listen(&mut phone);
    let sent = phone.received();
    assert!(
        matches!(&sent[..], [Outgoing::Listen { channel }] if *channel == CHANNEL.name()),
        "the half is told that the app listens: {sent:?}"
    );
    assert!(emit(&mut phone, wire::TAPPED, &VALID));
    assert_eq!(*taps.borrow(), [tap()], "told once");
}

#[test]
fn without_on_tap_nothing_listens() {
    let mut phone = Phone::new();
    phone.show(0, crate::Notification::fixed("Done"));
    phone.deliver();
    let sent = phone.received();
    assert!(!sent.iter().any(|m| matches!(m, Outgoing::Listen { .. })));
}

#[test]
fn the_end_of_its_scope_stops_the_listener() {
    let mut phone = Phone::new();
    let screen = screen(&mut phone);
    phone.update(|| screen.run(|| on_tap(|_| panic!("the screen is gone"))));
    phone.update(|| screen.dispose());
    assert!(!emit(&mut phone, wire::TAPPED, &VALID));
}
