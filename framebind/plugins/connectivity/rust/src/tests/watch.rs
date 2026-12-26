//! The reactive form: `watch` follows the `CHANGED` events and is filled by one `STATE` call.

use framebind_core::plugin::{Outgoing, PluginError};
use framebind_core::{Signal, create_scope};
use framebind_test::TestApp;

use crate::platform::write_state;
use crate::{CHANNEL, Connectivity, NetworkKind, watch};

use super::{CHANGED, Phone, STATE};

const WIFI: Connectivity = Connectivity::new(true, false, NetworkKind::Wifi);
const CELLULAR: Connectivity = Connectivity::new(true, true, NetworkKind::Cellular);
const OFFLINE: Connectivity = Connectivity::new(false, false, NetworkKind::None);

fn read(phone: &mut Phone, state: Signal<Option<Connectivity>>) -> Option<Connectivity> {
    phone.update(|| state.get())
}

/// The id of the one `STATE` call the platform half received since the last take.
fn state_call(phone: &Phone) -> u64 {
    let ids: Vec<u64> = phone
        .received()
        .into_iter()
        .filter_map(|message| match message {
            Outgoing::Call { id, method, .. } if method == STATE => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 1, "one state call");
    ids[0]
}

/// The platform half answers call `id` with `result`, and it is delivered.
fn reply(phone: &mut Phone, id: u64, result: Result<Vec<u8>, PluginError>) {
    phone.app.app().plugin_bridge().reply(id, result);
    phone.deliver();
}

#[test]
fn a_change_event_updates_the_watch() {
    let mut phone = Phone::silent();
    let state = phone.update(watch);
    phone.deliver();
    assert_eq!(read(&mut phone, state), None, "nothing has arrived");
    phone.emit(CHANGED, write_state(WIFI));
    assert_eq!(read(&mut phone, state), Some(WIFI));
    phone.emit(CHANGED, write_state(OFFLINE));
    assert_eq!(read(&mut phone, state), Some(OFFLINE));
}

#[test]
fn the_state_reply_fills_the_watch() {
    let mut phone = Phone::silent();
    let state = phone.update(watch);
    phone.deliver();
    let id = state_call(&phone);
    reply(&mut phone, id, Ok(write_state(CELLULAR)));
    assert_eq!(read(&mut phone, state), Some(CELLULAR));
}

#[test]
fn a_change_wins_over_a_later_state_reply() {
    let mut phone = Phone::silent();
    let state = phone.update(watch);
    phone.deliver();
    let id = state_call(&phone);
    phone.emit(CHANGED, write_state(WIFI));
    reply(&mut phone, id, Ok(write_state(OFFLINE)));
    assert_eq!(read(&mut phone, state), Some(WIFI), "the event is newer");
}

#[test]
fn a_malformed_event_keeps_the_last_value() {
    let mut phone = Phone::silent();
    let state = phone.update(watch);
    // Each refused payload would read as a state other than the last one if it were accepted.
    phone.emit(CHANGED, write_state(OFFLINE));
    for bytes in [
        vec![],
        vec![1, 0],
        vec![2, 0, 1],
        vec![1, 0, 5],
        vec![1, 0, 1, 0],
    ] {
        phone.emit(CHANGED, bytes);
        assert_eq!(read(&mut phone, state), Some(OFFLINE));
    }
}

#[test]
fn another_event_id_is_ignored() {
    let mut phone = Phone::silent();
    let state = phone.update(watch);
    phone.emit(CHANGED, write_state(WIFI));
    phone.emit(CHANGED + 1, write_state(OFFLINE));
    assert_eq!(read(&mut phone, state), Some(WIFI));
}

#[test]
fn a_refused_state_reply_leaves_the_watch_empty() {
    let mut phone = Phone::silent();
    let state = phone.update(watch);
    phone.deliver();
    let id = state_call(&phone);
    reply(&mut phone, id, Ok(vec![1, 0, 9]));
    assert_eq!(read(&mut phone, state), None);
}

#[test]
fn a_missing_state_leaves_the_watch_empty() {
    let mut phone = Phone::silent();
    let state = phone.update(watch);
    phone.deliver();
    let id = state_call(&phone);
    reply(&mut phone, id, Err(PluginError::Missing));
    assert_eq!(read(&mut phone, state), None);
    phone.emit(CHANGED, write_state(WIFI));
    assert_eq!(read(&mut phone, state), Some(WIFI), "the next known state");
}

#[test]
fn with_no_half_the_watch_stays_empty() {
    let mut app = TestApp::bare();
    let state = app.update(watch);
    app.app_mut().deliver_plugin();
    assert_eq!(app.update(|| state.get()), None);
}

#[test]
fn ending_the_scope_stops_listening() {
    let mut phone = Phone::silent();
    let screen = phone.update(|| create_scope(None));
    let state = phone.update(|| screen.run(watch));
    phone.deliver();
    let listens = |messages: &[Outgoing], stop: bool| {
        messages
            .iter()
            .filter(|message| match message {
                Outgoing::Listen { channel } => !stop && *channel == CHANNEL.name(),
                Outgoing::Unlisten { channel } => stop && *channel == CHANNEL.name(),
                _ => false,
            })
            .count()
    };
    let before = phone.received();
    assert_eq!(listens(&before, false), 1, "the watch listens");
    phone.update(|| screen.dispose());
    let after = phone.received();
    assert_eq!(listens(&after, true), 1, "the end of its scope stops it");
    let queued = phone
        .app
        .app()
        .plugin_bridge()
        .event(CHANNEL.name(), CHANGED, write_state(WIFI));
    assert!(!queued, "nobody listens any more");
    assert!(!phone.update(|| state.is_alive()), "the signal is gone");
}
