//! A fake session: it records each task it is given and keeps the task's body until the task
//! ends, as the platform keeps the body's data object; the test drives each task's response,
//! body and end. A cancel ends the task with the URL system's cancel code, as the platform's
//! cancel leads to the completion with -999.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

use framebind_plugin_https::platform::{RequestBody, TaskSpec};
use zeroize::Zeroizing;

use super::{LONG, lock};
use crate::engine::{
    CallEvents, Disposition, Flow, Session, SessionOpener, StartError, TaskEnd, TaskHandle,
};

/// The URL system's code of a cancelled task (`NSURLErrorCancelled`).
pub(super) const CANCELLED: i64 = -999;

/// What one start was given, copied; the copies are wiped when the record drops.
#[derive(Debug)]
pub(super) struct Sent {
    pub(super) handle: TaskHandle,
    pub(super) method: &'static str,
    pub(super) url: Zeroizing<String>,
    pub(super) headers: Vec<(String, Zeroizing<Vec<u8>>)>,
    pub(super) body: Option<Zeroizing<Vec<u8>>>,
    pub(super) deadline_ms: u32,
}

/// What happened, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Start(TaskHandle),
    End(TaskHandle),
}

/// A task that has not ended: its events and its body, kept until it ends.
struct Live {
    events: Arc<CallEvents>,
    body: Option<RequestBody>,
}

#[derive(Default)]
struct FakeState {
    next: u64,
    live: HashMap<u64, Live>,
    sent: Vec<Sent>,
    /// How many starts the engine kept the handle of (`Session::handle_kept`).
    kept: usize,
    steps: Vec<Step>,
    cancels: Vec<TaskHandle>,
    most_live: usize,
    /// The concurrency each open was given.
    opens: Vec<usize>,
    closes: usize,
    open_error: Option<StartError>,
    start_error: Option<StartError>,
    /// Parks the next start before it returns: it says so on the first, then waits on the
    /// second.
    park: Option<(Sender<()>, Receiver<()>)>,
}

pub(super) struct Fake {
    state: Mutex<FakeState>,
    changed: Condvar,
}

impl Fake {
    pub(super) fn new() -> Arc<Fake> {
        Arc::new(Fake {
            state: Mutex::new(FakeState::default()),
            changed: Condvar::new(),
        })
    }

    /// The half's way to open a session: this fake, recording the concurrency it is given, or
    /// the error a test set.
    pub(super) fn opener(fake: &Arc<Fake>) -> Option<SessionOpener> {
        let fake = Arc::clone(fake);
        Some(Box::new(move |concurrency| {
            let mut state = lock(&fake.state);
            state.opens.push(concurrency);
            if let Some(error) = state.open_error {
                return Err(error);
            }
            drop(state);
            Ok(Arc::clone(&fake) as Arc<dyn Session>)
        }))
    }

    pub(super) fn fail_open(&self, error: StartError) {
        lock(&self.state).open_error = Some(error);
    }

    pub(super) fn fail_start(&self, error: StartError) {
        lock(&self.state).start_error = Some(error);
    }

    pub(super) fn park_start(&self, parked: Sender<()>, go: Receiver<()>) {
        lock(&self.state).park = Some((parked, go));
    }

    /// Waits until `count` tasks started and the engine kept each one's handle, as a start that
    /// returned does before the platform's first event; the handle of the last of them. While a
    /// start is parked, `with_sent` reads the task's handle instead.
    pub(super) fn wait_started(&self, count: usize) -> TaskHandle {
        let state = lock(&self.state);
        let (state, timeout) = self
            .changed
            .wait_timeout_while(state, LONG, |s| s.sent.len() < count || s.kept < count)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(!timeout.timed_out(), "{count} tasks started");
        state.sent[count - 1].handle
    }

    /// [`wait_started`](Self::wait_started), and then until the half knows that task's handle.
    /// From then on only the thread that records a reason cancels the task, so a test can say
    /// which cancels came.
    pub(super) fn wait_known(&self, count: usize) -> TaskHandle {
        let task = self.wait_started(count);
        let events = self.events(task).expect("a live task");
        assert!(events.wait_handle(LONG), "the half knows task {count}");
        task
    }

    pub(super) fn with_sent<R>(&self, read: impl FnOnce(&[Sent]) -> R) -> R {
        read(&lock(&self.state).sent)
    }

    pub(super) fn started(&self) -> usize {
        lock(&self.state).sent.len()
    }

    pub(super) fn steps(&self) -> Vec<Step> {
        lock(&self.state).steps.clone()
    }

    pub(super) fn cancels(&self) -> Vec<TaskHandle> {
        lock(&self.state).cancels.clone()
    }

    pub(super) fn most_live(&self) -> usize {
        lock(&self.state).most_live
    }

    pub(super) fn opens(&self) -> Vec<usize> {
        lock(&self.state).opens.clone()
    }

    pub(super) fn closes(&self) -> usize {
        lock(&self.state).closes
    }

    fn events(&self, task: TaskHandle) -> Option<Arc<CallEvents>> {
        lock(&self.state)
            .live
            .get(&task.0)
            .map(|live| Arc::clone(&live.events))
    }

    /// The response of `task`: `status`, the headers the platform reads back by name (ASCII
    /// case-insensitive, as `valueForHTTPHeaderField`), and the expected length. A `Cancel`
    /// ends the task with -999, as the platform's completion does after it.
    pub(super) fn respond(
        &self,
        task: TaskHandle,
        status: i64,
        headers: &[(&str, &str)],
        expected: i64,
    ) -> Disposition {
        let events = self.events(task).expect("a live task");
        let mut header = |name: &str| {
            headers
                .iter()
                .find(|(have, _)| have.eq_ignore_ascii_case(name))
                .map(|(_, value)| Zeroizing::new((*value).to_owned()))
        };
        let disposition = events.response(status, expected, &mut header);
        if disposition == Disposition::Cancel {
            self.end(task, TaskEnd::UrlError(CANCELLED));
        }
        disposition
    }

    /// An authentication challenge of `task` whose failure response has `status` and the headers
    /// the platform reads back by name, as the delegate hands it over before it cancels the
    /// challenge; the test ends the task.
    pub(super) fn challenge(&self, task: TaskHandle, status: i64, headers: &[(&str, &str)]) {
        let events = self.events(task).expect("a live task");
        let mut header = |name: &str| {
            headers
                .iter()
                .find(|(have, _)| have.eq_ignore_ascii_case(name))
                .map(|(_, value)| Zeroizing::new((*value).to_owned()))
        };
        events.challenged(status, &mut header);
    }

    /// A response whose header lookup panics, as a delegate method that panics.
    pub(super) fn respond_panicking(&self, task: TaskHandle) -> Disposition {
        let events = self.events(task).expect("a live task");
        let mut header = |_: &str| -> Option<Zeroizing<String>> { panic!("a delegate fault") };
        let disposition = events.response(200, -1, &mut header);
        if disposition == Disposition::Cancel {
            self.end(task, TaskEnd::UrlError(CANCELLED));
        }
        disposition
    }

    /// A body chunk of `task`; a `Cancel` cancels the task, as the delegate does.
    pub(super) fn data(&self, task: TaskHandle, chunk: &[u8]) -> Flow {
        let Some(events) = self.events(task) else {
            return Flow::Cancel;
        };
        let flow = events.body(chunk);
        if flow == Flow::Cancel {
            self.cancel(&task);
        }
        flow
    }

    /// Ends `task` with `end`, once: its body drops here, on the calling thread.
    pub(super) fn end(&self, task: TaskHandle, end: TaskEnd) {
        let mut state = lock(&self.state);
        let Some(live) = state.live.remove(&task.0) else {
            return;
        };
        state.steps.push(Step::End(task));
        drop(state);
        self.changed.notify_all();
        drop(live.body);
        live.events.complete(end);
    }
}

impl Session for Fake {
    fn start(&self, task: TaskSpec, events: Arc<CallEvents>) -> Result<TaskHandle, StartError> {
        let mut state = lock(&self.state);
        if let Some(error) = state.start_error {
            return Err(error);
        }
        state.next += 1;
        let handle = TaskHandle(state.next);
        let TaskSpec {
            method,
            url,
            headers,
            deadline_ms,
            body,
            ..
        } = task;
        state.sent.push(Sent {
            handle,
            method: method.to_str().expect("ASCII"),
            url,
            headers,
            body: body
                .as_ref()
                .map(|body| Zeroizing::new(body.bytes().to_vec())),
            deadline_ms,
        });
        state.steps.push(Step::Start(handle));
        state.live.insert(handle.0, Live { events, body });
        state.most_live = state.most_live.max(state.live.len());
        let park = state.park.take();
        drop(state);
        self.changed.notify_all();
        if let Some((parked, go)) = park {
            let _ = parked.send(());
            let _ = go.recv_timeout(LONG);
        }
        Ok(handle)
    }

    fn cancel(&self, task: &TaskHandle) {
        lock(&self.state).cancels.push(*task);
        self.end(*task, TaskEnd::UrlError(CANCELLED));
    }

    fn handle_kept(&self, _task: &TaskHandle) {
        lock(&self.state).kept += 1;
        self.changed.notify_all();
    }

    /// Ends every task with -999, as `invalidateAndCancel` does.
    fn close(&self) {
        let mut state = lock(&self.state);
        state.closes += 1;
        let live: Vec<u64> = state.live.keys().copied().collect();
        drop(state);
        for id in live {
            self.end(TaskHandle(id), TaskEnd::UrlError(CANCELLED));
        }
    }
}
