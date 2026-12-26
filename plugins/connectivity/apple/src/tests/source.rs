//! When a monitor starts and ends, and how long a read waits for its first path.

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_connectivity::platform::{NetworkSource, STATE};
use framebind_test::plugin::half::HalfDriver;

use super::LONG;
use super::fake::FakePaths;
use crate::half::ConnectivityHalf;
use crate::reading::{PathReading, SATISFIED, UNSATISFIED};
use crate::source::PathSource;

const WIFI: PathReading = PathReading {
    status: SATISFIED,
    is_expensive: false,
    is_constrained: false,
    uses_wifi: true,
    uses_cellular: false,
    uses_wired: false,
};
const CELLULAR: PathReading = PathReading {
    is_expensive: true,
    uses_wifi: false,
    uses_cellular: true,
    ..WIFI
};
const NO_ROUTE: PathReading = PathReading {
    status: UNSATISFIED,
    uses_wifi: false,
    ..WIFI
};
/// `nw_path_status_invalid`.
const INVALID: PathReading = PathReading { status: 0, ..WIFI };

const WIFI_BYTES: [u8; 3] = [1, 0, 1];
const CELLULAR_BYTES: [u8; 3] = [1, 1, 2];
const OFFLINE_BYTES: [u8; 3] = [0, 0, 0];

#[test]
fn a_read_ends_its_monitor() {
    let paths = FakePaths::at(WIFI);
    let driver = HalfDriver::new(FakePaths::half(&paths));
    for reads in 1..=2 {
        let answer = driver.call(STATE, Vec::new()).answer();
        assert_eq!(answer, Ok(WIFI_BYTES.to_vec()));
        assert_eq!(paths.started(), reads);
        assert_eq!(paths.ended().len(), reads, "no monitor outlives its read");
    }
}

#[test]
fn a_read_takes_the_first_path() {
    let paths = FakePaths::silent();
    let driver = HalfDriver::new(FakePaths::half(&paths));
    let call = driver.call(STATE, Vec::new());
    paths.wait_started(1);
    paths.report(0, NO_ROUTE);
    assert_eq!(call.answer(), Ok(OFFLINE_BYTES.to_vec()));
    // A path on its way when the monitor ended reaches nobody.
    paths.report(0, WIFI);
    assert_eq!(paths.ended(), vec![0]);
}

#[test]
fn no_path_in_time_is_missing() {
    let paths = FakePaths::silent();
    let half = ConnectivityHalf::with_paths(Some(FakePaths::end_of(&paths)), Duration::ZERO);
    let driver = HalfDriver::new(Arc::new(half));
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Err(PluginError::Missing), "not known, not offline");
    assert_eq!(paths.ended(), vec![0], "the monitor ends with the wait");
}

#[test]
fn a_refused_monitor_is_missing() {
    let paths = FakePaths::at(WIFI);
    paths.refuse();
    let driver = HalfDriver::new(FakePaths::half(&paths));
    let log = driver.listen();
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Err(PluginError::Missing));
    driver.unlisten();
    driver.wait_for_hooks();
    assert_eq!(log.take(), Vec::new());
}

/// Stops its source when it is dropped, which waits for the source's lock, then tells.
struct StopOnDrop(Arc<PathSource>, mpsc::Sender<()>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop();
        let _ = self.1.send(());
    }
}

#[test]
fn a_refused_start_drops_its_callback_unlocked() {
    let paths = FakePaths::silent();
    paths.refuse();
    let source = Arc::new(PathSource::new(FakePaths::end_of(&paths), LONG));
    let (to, dropped) = mpsc::channel();
    let held = StopOnDrop(Arc::clone(&source), to);
    thread::spawn(move || {
        let _ = source.start(Arc::new(move |_| {
            let _held = &held;
        }));
    });
    dropped
        .recv_timeout(LONG)
        .expect("the callback is dropped with the lock free");
}

#[test]
fn a_watch_keeps_one_monitor() {
    let paths = FakePaths::at(WIFI);
    let driver = HalfDriver::new(FakePaths::half(&paths));
    let log = driver.listen();
    assert_eq!(log.wait_next().payload, WIFI_BYTES);
    paths.report(0, CELLULAR);
    assert_eq!(log.wait_next().payload, CELLULAR_BYTES);
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Ok(CELLULAR_BYTES.to_vec()), "the watch's last path");
    assert_eq!(paths.started(), 1, "a watched call starts no monitor");
    driver.unlisten();
    driver.wait_for_hooks();
    assert_eq!(paths.ended(), vec![0]);
}

#[test]
fn an_invalid_path_is_not_known() {
    let paths = FakePaths::at(WIFI);
    let driver = HalfDriver::new(FakePaths::half(&paths));
    let log = driver.listen();
    assert_eq!(log.wait_next().payload, WIFI_BYTES);
    paths.report(0, INVALID);
    let answer = driver.call(STATE, Vec::new()).answer();
    assert_eq!(answer, Err(PluginError::Missing));
    assert_eq!(log.take(), Vec::new(), "no event says so");
}

#[test]
fn a_path_after_the_stop_sends_nothing() {
    let paths = FakePaths::at(WIFI);
    let driver = HalfDriver::new(FakePaths::half(&paths));
    let log = driver.listen();
    assert_eq!(log.wait_next().payload, WIFI_BYTES);
    driver.unlisten();
    driver.wait_for_hooks();
    let log = driver.listen();
    assert_eq!(log.wait_next().payload, WIFI_BYTES, "a monitor of its own");
    paths.report(0, CELLULAR);
    assert_eq!(log.take(), Vec::new(), "the ended monitor's path");
    assert_eq!(paths.ended(), vec![0]);
}

#[test]
fn a_close_ends_the_watch() {
    let paths = FakePaths::silent();
    let driver = HalfDriver::new(FakePaths::half(&paths));
    let _log = driver.listen();
    driver.close();
    driver.wait_for_hooks();
    assert_eq!(paths.ended(), vec![0]);
}

#[test]
fn a_dropped_half_ends_its_watch() {
    // A host whose control thread cannot start drops the half with no `close`.
    let paths = FakePaths::silent();
    let half = FakePaths::half(&paths);
    half.listen(HalfEvents::new(Arc::new(|_, _| {})));
    assert_eq!(paths.ended(), Vec::<usize>::new());
    drop(half);
    assert_eq!(paths.ended(), vec![0]);
}

#[test]
fn a_waiting_read_holds_no_hook() {
    let paths = FakePaths::silent();
    let driver = HalfDriver::new(FakePaths::half(&paths));
    let call = driver.call(STATE, Vec::new());
    paths.wait_started(1);
    // The read waits for its first path; every hook returns meanwhile.
    let _log = driver.listen();
    driver.unlisten();
    driver.cancel(&call);
    driver.close();
    driver.wait_for_hooks();
    assert_eq!(paths.ended(), vec![1], "the watch's; the read still waits");
    paths.report(0, WIFI);
    driver.wait_for_calls();
    assert_eq!(paths.ended(), vec![1, 0]);
}

#[test]
fn a_stop_inside_a_callback_returns() {
    let paths = FakePaths::silent();
    let source = Arc::new(PathSource::new(FakePaths::end_of(&paths), LONG));
    let inner = Arc::clone(&source);
    source
        .start(Arc::new(move |_| inner.stop()))
        .expect("the fake makes a monitor");
    let (done_to, done) = mpsc::channel();
    let reporting = Arc::clone(&paths);
    thread::spawn(move || {
        reporting.report(0, WIFI);
        let _ = done_to.send(());
    });
    done.recv_timeout(LONG).expect("the callback returns");
    assert_eq!(paths.ended(), vec![0]);
}
