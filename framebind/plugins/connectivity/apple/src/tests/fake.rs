use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;

use super::{LONG, lock};
use crate::half::ConnectivityHalf;
use crate::reading::PathReading;
use crate::source::{Monitor, OnPath, Paths};

type Handler = Arc<dyn Fn(PathReading) + Send + Sync>;

#[derive(Default)]
struct FakeState {
    current: Option<PathReading>,
    refuses: bool,
    /// Every monitor's handler, kept past its end: a path can still come then.
    handlers: Vec<Handler>,
    ended: Vec<usize>,
}

#[derive(Default)]
pub(super) struct FakePaths {
    state: Mutex<FakeState>,
    changed: Condvar,
}

impl FakePaths {
    pub(super) fn silent() -> Arc<FakePaths> {
        Arc::default()
    }

    pub(super) fn at(path: PathReading) -> Arc<FakePaths> {
        let paths = FakePaths::silent();
        lock(&paths.state).current = Some(path);
        paths
    }

    pub(super) fn refuse(&self) {
        lock(&self.state).refuses = true;
    }

    /// Also works after the monitor's end.
    pub(super) fn report(&self, monitor: usize, path: PathReading) {
        let handler = Arc::clone(&lock(&self.state).handlers[monitor]);
        handler(path);
    }

    pub(super) fn wait_started(&self, count: usize) {
        let (state, waited) = self
            .changed
            .wait_timeout_while(lock(&self.state), LONG, |state| {
                state.handlers.len() < count
            })
            .unwrap_or_else(PoisonError::into_inner);
        drop(state);
        assert!(!waited.timed_out(), "{count} monitors started");
    }

    pub(super) fn started(&self) -> usize {
        lock(&self.state).handlers.len()
    }

    pub(super) fn ended(&self) -> Vec<usize> {
        lock(&self.state).ended.clone()
    }

    pub(super) fn end_of(paths: &Arc<FakePaths>) -> Box<dyn Paths> {
        Box::new(FakeEnd(Arc::clone(paths)))
    }

    pub(super) fn half(paths: &Arc<FakePaths>) -> Arc<ConnectivityHalf> {
        Arc::new(ConnectivityHalf::with_paths(
            Some(FakePaths::end_of(paths)),
            LONG,
        ))
    }
}

struct FakeEnd(Arc<FakePaths>);

impl Paths for FakeEnd {
    fn watch(&self, on_path: OnPath) -> Option<Box<dyn Monitor>> {
        let handler: Handler = Arc::from(on_path);
        let mut state = lock(&self.0.state);
        if state.refuses {
            return None;
        }
        let number = state.handlers.len();
        state.handlers.push(Arc::clone(&handler));
        let current = state.current;
        drop(state);
        self.0.changed.notify_all();
        if let Some(path) = current {
            thread::spawn(move || handler(path));
        }
        Some(Box::new(FakeMonitor {
            number,
            paths: Arc::clone(&self.0),
        }))
    }
}

struct FakeMonitor {
    number: usize,
    paths: Arc<FakePaths>,
}

impl Monitor for FakeMonitor {}

impl Drop for FakeMonitor {
    fn drop(&mut self) {
        lock(&self.paths.state).ended.push(self.number);
    }
}
