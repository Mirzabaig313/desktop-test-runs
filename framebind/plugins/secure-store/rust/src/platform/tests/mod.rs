//! The engine over a fake keeper, run by the driver as a host runs a half: what each request is
//! answered with and in which order it is judged, the threads, and that no copy of a secret stays.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use framebind_core::plugin::{HalfCall, HalfReply, PluginError, Writer};
use framebind_test::free_spy::watch;
use framebind_test::plugin::half::{CallTicket, HalfDriver};

use super::{ErrorCode, SecureStoreEngine, Strength};
use crate::wire::{Switches, request};

mod cancel;
mod checks;
pub(crate) mod fake;
mod keeping;
mod order;
mod request_reader;
mod strength;
mod threads;
mod turns;
mod unlock;
mod wipes;

pub(crate) use fake::{FakeKeeper, Rig, rig};

/// A hang guard only: every wait ends by the event it waits for.
pub(super) const HANG_GUARD: Duration = Duration::from_secs(10);

/// The guard of a keeper that hangs on purpose: longer than the tests' own, so a test that waits
/// for the wrong thing fails by its own guard and never passes by this one.
pub(super) const KEEPER_GUARD: Duration = Duration::from_secs(30);

/// A secret of the wipe tests, which nothing else in a message looks like.
pub(super) const MARKER: &str = "marker of a stored secret";

const NAME: &str = "refresh-token";
const ANY: Strength = Strength::any_strength();
const APP_ONLY: Strength = Strength::app_only();
const HARDWARE: Strength = Strength::any_strength().in_hardware();
const BOTH: Strength = Strength::app_only().in_hardware();

/// The method and the payload of a call.
type Call = (u32, Vec<u8>);

/// What a call is answered with.
type Answer = Result<Vec<u8>, PluginError>;

/// The seam in every thread of the engine: a test can have the system refuse one, and learns when
/// one ended and how many blocks it freed that still held [`MARKER`].
#[derive(Default)]
pub(in crate::platform) struct ThreadSeam {
    refuses: AtomicBool,
    /// In place of `MARKER`.
    marker: Mutex<Option<&'static str>>,
    ended: Mutex<Option<Sender<EndedThread>>>,
}

/// A thread of the engine that ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct EndedThread {
    pub(super) name: String,
    /// The blocks it freed that held the marker.
    pub(super) freed: u32,
}

impl ThreadSeam {
    /// What the thread `name` runs in place of `body`: `body`, watched. `None` when the test has it
    /// refused, and `body` has dropped then.
    pub(in crate::platform) fn around(
        &self,
        name: &str,
        body: impl FnOnce() + Send + 'static,
    ) -> Option<impl FnOnce() + Send + 'static> {
        if self.refuses.load(Ordering::SeqCst) {
            return None;
        }
        let ended = self
            .ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let name = name.to_owned();
        let marker = *self.marker.lock().unwrap_or_else(PoisonError::into_inner);
        let marker = marker.unwrap_or(MARKER);
        Some(move || {
            let ((), freed) = watch(marker, body);
            if let Some(ended) = ended {
                // The test may be over.
                let _ = ended.send(EndedThread { name, freed });
            }
        })
    }

    fn watch_for(&self, marker: &'static str) {
        *self.marker.lock().unwrap_or_else(PoisonError::into_inner) = Some(marker);
    }

    fn refuse(&self, refuses: bool) {
        self.refuses.store(refuses, Ordering::SeqCst);
    }

    fn tell(&self, ended: Sender<EndedThread>) {
        *self.ended.lock().unwrap_or_else(PoisonError::into_inner) = Some(ended);
    }
}

fn next<T>(from: &Receiver<T>, what: &str) -> T {
    from.recv_timeout(HANG_GUARD).expect(what)
}

/// What a platform half answers with `code`.
fn refused(code: ErrorCode) -> Answer {
    Err(code.into())
}

/// The version alone.
fn done() -> Answer {
    Ok(vec![1])
}

fn found(secret: &[u8]) -> Answer {
    let mut w = Writer::new();
    w.u8(1).u8(1).bytes(secret);
    Ok(w.finish())
}

fn none() -> Answer {
    Ok(vec![1, 0])
}

fn put(strength: Strength, name: &str, secret: &[u8]) -> Call {
    let request = request::put(Switches::of(strength), name, secret);
    (super::PUT, request.finish())
}

fn get(strength: Strength, name: &str) -> Call {
    let request = request::get(Switches::of(strength), name);
    (super::GET, request.finish())
}

fn delete(name: &str) -> Call {
    (super::DELETE, request::delete(name).finish())
}

fn clear() -> Call {
    (super::CLEAR, request::clear().finish())
}

fn security(strength: Strength) -> Call {
    let request = request::security(Switches::of(strength));
    (super::SECURITY, request.finish())
}

fn unlock(strength: Strength) -> Call {
    let request = request::unlock(Switches::of(strength));
    (super::UNLOCK, request.finish())
}

/// A call made by hand, on the host's `flag` of its cancel; its answer goes to the receiver.
fn call_by_hand(
    id: u64,
    (method, payload): Call,
    flag: &Arc<AtomicBool>,
) -> (HalfCall, Receiver<Answer>) {
    let (answer_to, answer) = mpsc::channel();
    let reply = HalfReply::new(
        id,
        true,
        Arc::clone(flag),
        Arc::new(move |_, result| {
            let _ = answer_to.send(result);
        }),
    );
    (HalfCall::new(id, method, true, payload, reply), answer)
}
