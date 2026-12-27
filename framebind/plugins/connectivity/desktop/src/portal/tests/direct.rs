//! The half's answer beside the portal's own, read with a plain `GetStatus` call of `zbus` that
//! uses nothing of this crate's or of `framebind-portal`'s.

use std::collections::HashMap;

use framebind_plugin_connectivity::platform::CHANGED;
use zbus::Address;
use zbus::connection::Builder;
use zbus::zvariant::OwnedValue;

use super::fake::FakePortal;
use super::fixture::{TestBus, bounded};
use super::{driver, full_status, state};

/// What the portal answers a program that asks it itself, on the plugin's wire: online, metered,
/// and the kind, 4 (other) with a network and 0 with none.
fn asked_directly(address: &Address) -> Vec<u8> {
    let status: HashMap<String, OwnedValue> = bounded(async {
        let connection = Builder::address(address.clone())?.build().await?;
        let reply = connection
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.NetworkMonitor"),
                "GetStatus",
                &(),
            )
            .await?;
        reply.body().deserialize()
    })
    .expect("the portal answers");
    let flag = |key: &str| bool::try_from(&status[key]).expect("a flag");
    let connectivity = u32::try_from(&status["connectivity"]).expect("a number");
    let is_available = flag("available");
    vec![
        u8::from(is_available && connectivity == 4),
        u8::from(is_available && flag("metered")),
        if is_available { 4 } else { 0 },
    ]
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_call_and_a_watch_give_what_the_portal_answers_directly() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus, full_status(true, false, 4));
    let asking = driver(&bus.address);
    let watching = driver(&bus.address);
    let log = watching.listen();
    let mut told = log.wait_next().payload;
    // Every answer a portal can give that does not contradict itself.
    let networks = (1..=4).flat_map(|level| [(true, false, level), (true, true, level)]);
    let none = (1..=3).flat_map(|level| [(false, false, level), (false, true, level)]);
    for (available, metered, connectivity) in networks.chain(none) {
        let shown = format!("available {available}, metered {metered}, {connectivity}");
        portal.answer("GetStatus", full_status(available, metered, connectivity));
        let direct = asked_directly(&bus.address);
        assert_eq!(state(&asking), Ok(direct.clone()), "{shown}");
        portal.signal_changes(1);
        // The app is told of a state that differs from the last one alone.
        if told != direct {
            let event = log.wait_next();
            assert_eq!(event.event, CHANGED);
            told = event.payload;
        }
        assert_eq!(told, direct, "{shown}");
    }
}
