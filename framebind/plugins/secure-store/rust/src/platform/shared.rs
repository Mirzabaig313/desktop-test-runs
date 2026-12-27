//! What the engine and its threads share, and how a thread runs the keeper.
//!
//! A thread owns its turn as a value, [`WorkTurn`] or [`UnlockTurn`], whose drop gives the turn
//! back with the answer. So the call is answered, and the next one goes on, also when the keeper
//! panics and when the system starts no thread: the turn then drops with the thread's code.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::thread;

use framebind_core::plugin::{HalfCall, HalfReply, PluginError};
use framebind_text::unwind::drop_panic_payload;

use super::reply::{self, Reply};
use super::turns::{Place, Turns};
use super::{ErrorCode, SecretKeeper, UnlockCancel};

/// What a call is answered with.
type Answer = Result<Reply, PluginError>;

const WORK_THREAD: &str = "framebind-store-work";
const UNLOCK_THREAD: &str = "framebind-store-unlock";

pub(super) struct Shared<K> {
    pub(super) keeper: K,
    pub(super) turns: Turns,
    #[cfg(test)]
    pub(super) seam: super::tests::ThreadSeam,
}

impl<K: SecretKeeper> Shared<K> {
    pub(super) fn new(keeper: K, place: Arc<Place>) -> Shared<K> {
        Shared {
            keeper,
            turns: Turns::at(place),
            #[cfg(test)]
            seam: super::tests::ThreadSeam::default(),
        }
    }

    /// Runs `work` on a thread of its own, which answers the call, and waits until it ended or
    /// nobody wants it any more. `work` gets a question to ask before it changes anything: whether
    /// the call is still wanted. What it owns drops on that thread.
    pub(super) fn work(
        self: &Arc<Self>,
        call: HalfCall,
        work: impl FnOnce(&K, &dyn Fn() -> bool) -> Result<Reply, ErrorCode> + Send + 'static,
    ) {
        let job = match self.turns.begin_work(&call) {
            Ok(job) => job,
            Err(refusal) => return call.reply(Err(refusal)),
        };
        let mut turn = WorkTurn {
            shared: Arc::clone(self),
            job,
            reply: Some(call.into_reply()),
            answer: unavailable(),
        };
        self.start_thread(WORK_THREAD, move || {
            let shared = Arc::clone(&turn.shared);
            let answer = caught(|| work(&shared.keeper, &|| turn.is_wanted()));
            turn.answer = answer;
            drop(turn);
            // The last share of the keeper can be this one.
            drop(shared);
        });
        self.turns.wait_for_work(job);
    }

    /// Runs `unlock` on a thread of its own, which answers `reply`; waits for nothing.
    pub(super) fn unlock(
        self: &Arc<Self>,
        reply: HalfReply,
        cancel: UnlockCancel,
        unlock: impl FnOnce(&K, &UnlockCancel) -> Result<(), ErrorCode> + Send + 'static,
    ) {
        let mut turn = UnlockTurn {
            shared: Arc::clone(self),
            reply: Some(reply),
            answer: unavailable(),
        };
        self.start_thread(UNLOCK_THREAD, move || {
            let shared = Arc::clone(&turn.shared);
            let answer = caught(|| unlock(&shared.keeper, &cancel));
            turn.answer = answer.map(|()| reply::empty());
            // The keeper's hook drops here, and its drop is the keeper's code.
            let _ = caught(|| {
                cancel.end();
                Ok(())
            });
            drop(turn);
            drop(shared);
        });
    }

    /// Starts a thread that ends with `body`. Where the system refuses one, `body` drops here.
    fn start_thread(&self, name: &str, body: impl FnOnce() + Send + 'static) {
        let body = move || {
            if let Err(panic) = catch_unwind(AssertUnwindSafe(body)) {
                drop_panic_payload(panic);
            }
        };
        #[cfg(test)]
        let Some(body) = self.seam.around(name, body) else {
            return;
        };
        let thread = thread::Builder::new().name(name.to_owned());
        // Not joined: a keeper that hangs keeps its own thread and nothing else.
        drop(thread.spawn(body));
    }
}

/// The turn of one call of the keeper. It keeps the call's reply, whose flag says that the call was
/// cancelled also when the host's `cancel` comes late or not at all.
struct WorkTurn<K: SecretKeeper> {
    shared: Arc<Shared<K>>,
    job: u64,
    reply: Option<HalfReply>,
    answer: Answer,
}

impl<K: SecretKeeper> WorkTurn<K> {
    fn is_wanted(&self) -> bool {
        let is_cancelled = self.reply.as_ref().is_some_and(HalfReply::is_cancelled);
        !is_cancelled && self.shared.turns.is_wanted(self.job)
    }
}

impl<K: SecretKeeper> Drop for WorkTurn<K> {
    /// The answer goes out first, and the turn is free after it, also when the host's code panics.
    fn drop(&mut self) {
        let _free = FreeAfter(&self.shared.turns);
        let mut answer = std::mem::replace(&mut self.answer, unavailable());
        if !self.is_wanted() {
            // What the keeper answered is wiped here.
            answer = Err(if self.shared.turns.is_closed() {
                PluginError::HostGone
            } else {
                ErrorCode::Cancelled.into()
            });
        }
        if let Some(reply) = self.reply.take() {
            // Out of its wiping type only here: the reply wipes what it does not send.
            reply.send(answer.map(Reply::into_vec));
        }
    }
}

/// Ends the work when it drops.
struct FreeAfter<'a>(&'a Turns);

impl Drop for FreeAfter<'_> {
    fn drop(&mut self) {
        self.0.end_work();
    }
}

/// The turn of the `unlock`. It is free again before the answer goes out, so an app that unlocks
/// again at once finds it free.
struct UnlockTurn<K: SecretKeeper> {
    shared: Arc<Shared<K>>,
    reply: Option<HalfReply>,
    answer: Answer,
}

impl<K: SecretKeeper> Drop for UnlockTurn<K> {
    fn drop(&mut self) {
        self.shared.turns.end_unlock();
        let answer = std::mem::replace(&mut self.answer, unavailable());
        if let Some(reply) = self.reply.take() {
            reply.send(answer.map(Reply::into_vec));
        }
    }
}

/// Runs code of the keeper's. Its panic is `Unavailable`.
fn caught<T>(run: impl FnOnce() -> Result<T, ErrorCode>) -> Result<T, PluginError> {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(result) => result.map_err(PluginError::from),
        Err(panic) => {
            drop_panic_payload(panic);
            Err(ErrorCode::Unavailable.into())
        }
    }
}

/// The answer of a turn that ends with none.
fn unavailable() -> Answer {
    Err(ErrorCode::Unavailable.into())
}
