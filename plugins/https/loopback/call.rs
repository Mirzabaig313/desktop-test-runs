//! One call to a half, run as the host's pool runs it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use framebind_core::plugin::{HalfAnswer, HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_plugin_https::platform::SEND;

use super::wire::{Reply, Wire};
use super::{HttpsHalf, LONG};

type Answer = Result<Vec<u8>, PluginError>;

pub struct Running {
    id: u64,
    cancelled: Arc<AtomicBool>,
    answers: Receiver<Answer>,
    returned: Receiver<()>,
}

impl Running {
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

    /// Waits for `call` to return, and gives its one answer, if any.
    pub fn finished(&self) -> Option<Answer> {
        self.returned.recv_timeout(LONG).expect("the call returned");
        let answer = self.answers.try_recv().ok();
        assert!(self.answers.try_recv().is_err(), "one answer per call");
        answer
    }

    pub fn reply(&self) -> Reply {
        match self.finished() {
            Some(Ok(bytes)) => Reply::decode(&bytes),
            other => panic!("not a reply: {:?}", lengths(other)),
        }
    }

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
