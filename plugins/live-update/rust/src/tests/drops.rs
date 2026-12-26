//! A handle's `Drop` only sends its id: it needs no runtime and never panics, whatever state the
//! app is in.

use super::{Phone, fill_the_inbox, screen, shown, titled_as, titles};
use crate::wire::{END, END_ALL, SHOW};
use crate::{end_all, start};
use framebind_core::plugin::PluginError;

#[test]
fn a_drop_after_the_app_sends_nothing() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    assert_eq!(phone.calls(SHOW).len(), 1);
    let native = phone.native.clone();
    drop(phone);

    drop(live);
    assert!(native.take().is_empty(), "nothing reaches the native side");
}

#[test]
fn a_drop_outside_the_runtime_is_fine() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    // No `App::update` around the drop, as in a thread-local's destructor or a plain function.
    drop(live);
    phone.deliver();
    assert_eq!(phone.calls(END).len(), 1);
}

#[test]
fn a_drop_into_a_full_inbox_sends_nothing() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    fill_the_inbox(&mut phone);

    drop(live);
    phone.deliver();
    assert!(
        phone.calls(END).is_empty(),
        "the refused id is not sent again by the drop"
    );
}

#[test]
fn the_next_start_sends_a_lost_end() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    fill_the_inbox(&mut phone);
    drop(live);
    phone.deliver();

    let again = phone.update(|| start(titled_as("B"))).expect("starts");
    assert_eq!(
        phone.calls(END).len(),
        1,
        "the lost end goes out with the next start"
    );
    assert_eq!(titles(&phone.calls(SHOW)), ["A", "B"]);
    drop(again);
}

#[test]
fn a_lost_end_frees_its_slot() {
    let mut phone = Phone::new();
    let handles: Vec<_> = (0..crate::MAX_LIVE_UPDATES)
        .map(|_| phone.update(|| start(titled_as("A"))).expect("starts"))
        .collect();
    fill_the_inbox(&mut phone);
    drop(handles);
    phone.deliver();
    assert!(phone.update(|| start(titled_as("B"))).is_ok());
}

#[test]
fn a_drop_in_a_dead_screen_still_ends() {
    let mut phone = Phone::new();
    let screen = screen(&mut phone);
    let live = phone
        .update(|| screen.run(|| start(titled_as("A"))))
        .expect("starts");
    phone.update(|| screen.dispose());
    drop(live);
    phone.deliver();
    assert_eq!(phone.calls(END).len(), 1);
}

/// The state after the drop of a handle was refused: a show in flight, a newer content waiting.
fn lost_update_in_flight(phone: &mut Phone) -> u64 {
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    phone
        .update(|| live.update(titled_as("B")))
        .expect("updates");
    let first = phone.calls(SHOW)[0].id;
    fill_the_inbox(phone);
    drop(live);
    phone.deliver();
    first
}

#[test]
fn a_lost_update_answer_sends_only_the_end() {
    let mut phone = Phone::new();
    let first = lost_update_in_flight(&mut phone);
    phone.reply(first, shown(1));
    assert_eq!(titles(&phone.calls(SHOW)), ["A"], "B is not sent");
    assert_eq!(phone.calls(END).len(), 1, "the answer frees the slot");
}

#[test]
fn a_lost_update_is_not_retried_when_busy() {
    let mut phone = Phone::new();
    let first = lost_update_in_flight(&mut phone);
    phone.reply(first, Err(PluginError::Busy));
    assert_eq!(titles(&phone.calls(SHOW)), ["A"]);
    assert_eq!(phone.calls(END).len(), 1);
}

#[test]
fn end_all_ends_a_lost_slot() {
    let mut phone = Phone::new();
    let live = phone.update(|| start(titled_as("A"))).expect("starts");
    fill_the_inbox(&mut phone);
    drop(live);
    phone.deliver();
    phone.update(end_all);
    assert_eq!(phone.calls(END).len(), 1);
    assert_eq!(phone.calls(END_ALL).len(), 1);
}

#[test]
fn a_delivery_ends_a_lost_slot() {
    let mut phone = Phone::new();
    let lost = phone.update(|| start(titled_as("A"))).expect("starts");
    let other = phone.update(|| start(titled_as("B"))).expect("starts");
    fill_the_inbox(&mut phone);
    drop(lost);
    phone.deliver();
    drop(other);
    phone.deliver();
    assert_eq!(phone.calls(END).len(), 2, "the drop of B also ends A");
}
