//! One call to a half, run as the host's pool runs it: `PlatformHalf::call` on a thread of its
//! own, answered through its `HalfReply`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use framebind_core::plugin::{HalfAnswer, HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_plugin_https::platform::SEND;
use framebind_plugin_https_apple::HttpsHalf;

use super::LONG;
use super::wire::{Reply, Wire};

/// The answer a call got.
type Answer = Result<Vec<u8>, PluginError>;

pub struct Running {
    id: u64,
    cancelled: Arc<AtomicBool>,
    answers: Receiver<Answer>,
    returned: Receiver<()>,
}

impl Running {
    /// SEND call `id` of `wire` on `half`.
    pub fn send(half: &Arc<HttpsHalf>, id: u64, wire: &Wire) -> Running {
        let cancelled = Arc::new(AtomicBool::new(false));
        let (answer_to, answers) = mpsc::channel();
        let answer_to = Mutex::new(answer_to);
        let answer: HalfAnswer = Arc::new(move |_, result| {
            let _ = answer_to
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .send(result);
        });
        let reply = HalfReply::new(id, true, Arc::clone(&cancelled), answer);
        let call = HalfCall::new(id, SEND, true, wire.encode(), reply);
        let (returned_to, returned) = mpsc::channel();
        let half = Arc::clone(half);
        thread::spawn(move || {
            half.call(call);
            let _ = returned_to.send(());
        });
        Running {
            id,
            cancelled,
            answers,
            returned,
        }
    }

    /// Cancels the call as the host does: its flag first, then the half's `cancel`.
    pub fn cancel(&self, half: &HttpsHalf) {
        self.cancelled.store(true, Ordering::SeqCst);
        half.cancel(self.id);
    }

    /// Waits for `call` to return; its one answer, if it gave one. A call answers from its own
    /// thread, before it returns.
    pub fn finished(&self) -> Option<Answer> {
        self.returned.recv_timeout(LONG).expect("the call returned");
        let answer = self.answers.try_recv().ok();
        assert!(self.answers.try_recv().is_err(), "one answer per call");
        answer
    }

    /// The reply the call answered.
    pub fn reply(&self) -> Reply {
        match self.finished() {
            Some(Ok(bytes)) => Reply::decode(&bytes),
            other => panic!("not a reply: {:?}", lengths(other)),
        }
    }

    /// The error code the call answered.
    pub fn code(&self) -> i32 {
        match self.finished() {
            Some(Err(PluginError::Plugin { code, .. })) => code,
            other => panic!("not a plugin error: {:?}", lengths(other)),
        }
    }
}

/// An answer with a reply's length in place of its bytes, for a failure's message.
fn lengths(answer: Option<Answer>) -> Option<Result<usize, PluginError>> {
    answer.map(|answer| answer.map(|bytes| bytes.len()))
}
