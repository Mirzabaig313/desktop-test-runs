//! The half as a host sees it: its channel, its concurrency, its answers and events against the
//! plugin's vectors, and a half with no platform source.

use std::sync::Arc;

use framebind_core::plugin::{PlatformHalf, PluginError};
use framebind_plugin_connectivity::CHANNEL;
use framebind_plugin_connectivity::platform::{CHANGED, STATE};
use framebind_test::plugin::half::HalfDriver;
use framebind_test::wire_vectors::{hex_field, pairs, sections};

use super::LONG;
use super::fake::FakePaths;
use crate::half::ConnectivityHalf;
use crate::reading::{PathReading, SATISFIED, UNSATISFIED};

const VECTORS: &str = include_str!("../../../wire-vectors.txt");

/// A path that reads as the state of a vector's fields; `None` for a state no Apple path gives
/// (offline with a network's kind or metered).
fn path_of(fields: &str) -> Option<PathReading> {
    let pairs = pairs(fields).expect("a vector's fields are pairs");
    let value = |key: &str| {
        pairs
            .iter()
            .find_map(|(name, value)| (*name == key).then_some(*value))
            .expect("every state has the three fields")
    };
    let (online, metered, kind) = (value("online"), value("metered"), value("kind"));
    let is_online = online == "true";
    if !is_online && (metered, kind) != ("false", "none") {
        return None;
    }
    Some(PathReading {
        status: if is_online { SATISFIED } else { UNSATISFIED },
        is_expensive: metered == "true",
        is_constrained: false,
        uses_wifi: kind == "wifi",
        uses_cellular: kind == "cellular",
        uses_wired: kind == "wired",
    })
}

/// The path and the bytes of every valid vector `name` that an Apple path can give.
fn vectors(name: &str) -> Vec<(PathReading, Vec<u8>)> {
    let (valid, _) = sections(VECTORS).expect("every vector line has three parts");
    valid
        .iter()
        .filter(|vector| vector.name == name)
        .filter_map(|vector| {
            let bytes = hex_field(vector.hex).expect("a vector's hex");
            Some((path_of(vector.fields)?, bytes))
        })
        .collect()
}

#[test]
fn the_channel_is_the_rust_halfs() {
    let half = ConnectivityHalf::new();
    let channel = half.channel();
    assert_eq!(channel.name(), CHANNEL.name());
    assert_eq!(channel.is_sensitive(), CHANNEL.is_sensitive());
    assert_eq!(channel.message_limit(), CHANNEL.message_limit());
    assert_eq!(half.concurrency(), 1);
}

#[test]
fn every_reply_is_its_vector() {
    let replies = vectors("state-reply");
    assert_eq!(replies.len(), 5, "the vectors an Apple path can give");
    for (path, bytes) in replies {
        let driver = HalfDriver::new(FakePaths::half(&FakePaths::at(path)));
        assert_eq!(driver.call(STATE, Vec::new()).answer(), Ok(bytes));
    }
}

#[test]
fn every_event_is_its_vector() {
    let events = vectors("changed");
    assert_eq!(events.len(), 4, "the vectors an Apple path can give");
    let paths = FakePaths::silent();
    let driver = HalfDriver::new(FakePaths::half(&paths));
    let log = driver.listen();
    driver.wait_for_hooks();
    for (path, bytes) in events {
        paths.report(0, path);
        let sent = log.wait_next();
        assert_eq!((sent.event, sent.payload), (CHANGED, bytes));
    }
}

#[test]
fn a_wrong_call_starts_no_monitor() {
    let paths = FakePaths::silent();
    let driver = HalfDriver::new(FakePaths::half(&paths));
    let answer = driver.call(STATE, vec![0]).answer();
    assert_eq!(answer, Err(PluginError::BadMessage));
    let answer = driver.call(STATE + 1, Vec::new()).answer();
    assert_eq!(answer, Err(PluginError::UnknownMethod));
    assert_eq!(paths.started(), 0);
}

/// Checks that every call to `half` is answered `Missing` and that it sends nothing.
fn assert_unavailable(half: ConnectivityHalf) {
    let driver = HalfDriver::new(Arc::new(half));
    let log = driver.listen();
    for (method, payload) in [(STATE, vec![]), (STATE, vec![0]), (STATE + 1, vec![])] {
        let answer = driver.call(method, payload).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    driver.unlisten();
    driver.close();
    driver.wait_for_hooks();
    assert_eq!(log.take(), Vec::new());
}

#[test]
fn a_half_with_no_monitor_answers_missing() {
    assert_unavailable(ConnectivityHalf::with_paths(None, LONG));
}

#[cfg(not(target_vendor = "apple"))]
#[test]
fn off_apple_every_call_is_missing() {
    assert_unavailable(ConnectivityHalf::new());
}

#[test]
fn debug_hides_the_state() {
    let paths = FakePaths::silent();
    let half = FakePaths::half(&paths);
    let driver = HalfDriver::new(Arc::clone(&half) as Arc<dyn PlatformHalf>);
    let idle = format!("{half:?}");
    assert!(idle.contains("watching: false"), "{idle}");
    let _log = driver.listen();
    driver.wait_for_hooks();
    let before = format!("{half:?}");
    assert!(before.contains("watching: true"), "{before}");
    for (path, _) in vectors("changed") {
        paths.report(0, path);
        assert_eq!(format!("{half:?}"), before, "the state is not shown");
    }
}
