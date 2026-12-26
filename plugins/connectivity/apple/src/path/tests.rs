//! The real monitor's lifetimes on this Mac: each handler is let go once, after an early end, a
//! late one and one from inside the handler, and a panic stays inside it. The monitor gives the
//! current path with no network too, so no test here needs one.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use framebind_plugin_connectivity::platform::NetworkSource;

use super::{SystemPaths, read};
use crate::reading::connectivity_of;
use crate::source::{Monitor, PathSource, Paths};

/// A hang guard only: every wait ends by the event it waits for.
const LONG: Duration = Duration::from_secs(10);

/// Tells when it is dropped: a handler that owns it was let go.
struct DropTell(Sender<()>);

impl Drop for DropTell {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

fn drop_tell() -> (DropTell, Receiver<()>) {
    let (to, dropped) = mpsc::channel();
    (DropTell(to), dropped)
}

/// A monitor whose handler sends on the first receiver for each path and tells on the second
/// when it is let go.
fn watched(paths: &SystemPaths) -> (Box<dyn Monitor>, Receiver<()>, Receiver<()>) {
    let (path_to, path) = mpsc::channel();
    let (tell, freed) = drop_tell();
    let monitor = paths
        .watch(Box::new(move |_| {
            let _owned = &tell;
            let _ = path_to.send(());
        }))
        .expect("the system makes a monitor");
    (monitor, path, freed)
}

#[test]
fn a_null_path_reads_as_not_known() {
    assert_eq!(connectivity_of(read(std::ptr::null_mut())), None);
}

#[test]
fn an_ended_monitor_frees_its_handler() {
    let paths = SystemPaths::new();
    let (monitor, path, freed) = watched(&paths);
    path.recv_timeout(LONG).expect("the current path comes");
    assert!(freed.try_recv().is_err(), "the monitor keeps its handler");
    drop(monitor);
    freed.recv_timeout(LONG).expect("the handler is let go");
}

#[test]
fn an_early_end_frees_the_handler() {
    // Many rounds, each let go before its first path, with the queue let go behind the last.
    let freed: Vec<Receiver<()>> = {
        let paths = SystemPaths::new();
        (0..50)
            .map(|_| {
                let (monitor, _, freed) = watched(&paths);
                drop(monitor);
                freed
            })
            .collect()
    };
    for freed in freed {
        freed.recv_timeout(LONG).expect("the handler is let go");
    }
}

#[test]
fn a_stop_inside_the_handler_returns() {
    let source = Arc::new(PathSource::new(Box::new(SystemPaths::new()), LONG));
    let (stopped_to, stopped) = mpsc::channel();
    let (tell, freed) = drop_tell();
    let inner = Arc::clone(&source);
    source
        .start(Arc::new(move |_| {
            let _owned = &tell;
            inner.stop();
            let _ = stopped_to.send(());
        }))
        .expect("the system makes a monitor");
    stopped.recv_timeout(LONG).expect("the stop returns");
    freed.recv_timeout(LONG).expect("the handler is let go");
}

#[test]
fn a_panic_stays_inside_the_handler() {
    let paths = SystemPaths::new();
    let (tell, freed) = drop_tell();
    let (called_to, called) = mpsc::channel();
    let monitor = paths
        .watch(Box::new(move |_| {
            let _owned = &tell;
            let _ = called_to.send(());
            panic!("a handler's fault");
        }))
        .expect("the system makes a monitor");
    called.recv_timeout(LONG).expect("the current path comes");
    drop(monitor);
    freed.recv_timeout(LONG).expect("the handler is let go");
    let (_monitor, path, _) = watched(&paths);
    path.recv_timeout(LONG).expect("the queue still runs");
}
