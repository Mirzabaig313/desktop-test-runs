//! The decisions of a secure store half, over the system's store as a [`SecretKeeper`].

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf};
use framebind_text::unwind::drop_panic_payload;

use super::reply::{self, Reply};
use super::request::Request;
use super::shared::Shared;
use super::turns::Place;
use super::{ErrorCode, Hardware, Kept, KeptIn, SecretKeeper, Strength};
use crate::CHANNEL;
use crate::limits::MAX_SECRETS;
use crate::rules::check_secret_size;
use crate::secret::Secret;
use crate::security::{Readers, StoreSecurity};

/// Whether this build runs in the simulator of an Apple system, and only there: `app_only` passes
/// in it, so an app can be tried. It is decided by the compiler and by nothing that a half says.
pub(super) const IS_SIMULATOR: bool = cfg!(all(target_vendor = "apple", target_abi = "sim"));

/// A secure store half over a [`SecretKeeper`]: a [`PlatformHalf`] on the plugin's channel that a
/// platform's half hands its calls and hooks to.
///
/// - It makes the checks in the order of [`platform`](super), each before the keeper is asked for
///   more.
/// - Calls run one at a time, in the order they came, each on a thread `framebind-store-work`, for
///   all the engines over one type of keeper in the process. The host's thread waits until the
///   keeper answered or the call is cancelled, which the app's deadline does too. After that the
///   keeper goes on to its end and what it answers is wiped; a put that has not reached
///   [`SecretKeeper::put`] by then stores nothing. Until it ends, every call is [`ErrorCode::Busy`]
///   at once, a `DELETE` and a `CLEAR` too.
/// - A half has to pass `cancel` on. A host that calls it late or not at all sets the call's flag
///   first, so nothing is stored and nothing is answered; but the host's thread then waits until
///   the keeper ended, and the calls behind it wait too in place of being `Busy`.
/// - An [`UNLOCK`](super::UNLOCK) runs on a thread `framebind-store-unlock` beside the others. A
///   second one is [`ErrorCode::Busy`].
/// - A keeper that panics is [`ErrorCode::Unavailable`], and so is a thread that the system
///   refuses.
/// - An error of the keeper's is the call's answer. The engine then does nothing more: it deletes
///   nothing and asks for nothing weaker.
///
/// `cancel` and `close` wake the host's thread, run the hook of an `unlock` that waits, and wait
/// for nothing else. The engine's drop closes it. No thread is there while no call runs.
pub struct SecureStoreEngine<K: SecretKeeper> {
    pub(super) shared: Arc<Shared<K>>,
}

impl<K: SecretKeeper> SecureStoreEngine<K> {
    /// An engine over `keeper`, which asks it nothing until the first call.
    pub fn new(keeper: K) -> SecureStoreEngine<K> {
        SecureStoreEngine {
            shared: Arc::new(Shared::new(keeper, Place::of::<K>())),
        }
    }

    /// An engine that takes its turns at `place`.
    pub(super) fn at(keeper: K, place: Arc<Place>) -> SecureStoreEngine<K> {
        SecureStoreEngine {
            shared: Arc::new(Shared::new(keeper, place)),
        }
    }

    /// The caller has checked the switches.
    fn unlock(&self, call: HalfCall, strength: Strength) {
        match self.shared.turns.begin_unlock(&call) {
            Ok(Some(cancel)) => {
                self.shared
                    .unlock(call.into_reply(), cancel, move |keeper, cancel| {
                        check_strength(keeper, strength)?;
                        // A cancel during the check found no window to close.
                        if cancel.is_cancelled() {
                            return Err(ErrorCode::Cancelled);
                        }
                        keeper.unlock(strength, cancel)
                    });
            }
            // A store that is too weak hears that first, also behind another `unlock`.
            Ok(None) => self.shared.work(call, move |keeper, _| {
                check_strength(keeper, strength)?;
                Err(ErrorCode::Busy)
            }),
            Err(refusal) => call.reply(Err(refusal)),
        }
    }
}

impl<K: SecretKeeper> PlatformHalf for SecureStoreEngine<K> {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    /// 1, which keeps the calls in the order they came.
    fn concurrency(&self) -> usize {
        1
    }

    fn call(&self, call: HalfCall) {
        let mut call = call;
        let request = match Request::read(call.method(), call.take_payload()) {
            Ok(request) => request,
            Err(refusal) => return call.reply(Err(refusal)),
        };
        if let Err(refusal) = self.shared.turns.wait_until_free(&call) {
            return call.reply(Err(refusal));
        }
        if let Err(refusal) = request.check() {
            return call.reply(Err(refusal.into()));
        }
        if let Request::Unlock { switches } = request {
            return self.unlock(call, switches.known());
        }
        self.shared
            .work(call, |keeper, is_wanted| answer(keeper, is_wanted, request));
    }

    fn cancel(&self, id: u64) {
        self.shared.turns.cancel(id);
    }

    fn close(&self) {
        self.shared.turns.close();
    }
}

impl<K: SecretKeeper> Drop for SecureStoreEngine<K> {
    /// The hook of an `unlock` is the keeper's code and can panic.
    fn drop(&mut self) {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| self.shared.turns.close())) {
            drop_panic_payload(panic);
        }
    }
}

impl<K: SecretKeeper> fmt::Debug for SecureStoreEngine<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let counts = self.shared.turns.counts();
        f.debug_struct("SecureStoreEngine")
            .field("is_working", &counts.is_working)
            .field("is_unlocking", &counts.is_unlocking)
            .field("is_closed", &counts.is_closed)
            .finish_non_exhaustive()
    }
}

/// What a request that has passed its own checks is answered with.
fn answer(
    keeper: &impl SecretKeeper,
    is_wanted: &dyn Fn() -> bool,
    request: Request,
) -> Result<Reply, ErrorCode> {
    match request {
        Request::Put {
            switches,
            name,
            secret,
        } => put(keeper, is_wanted, &name, &secret, switches.known()),
        Request::Get { switches, name } => get(keeper, &name, switches.known()),
        Request::Delete { name } => {
            let deleted = keeper.delete(&name).map(reply::deleted);
            deleted.map_err(not_about_the_strength)
        }
        Request::Clear => {
            let cleared = keeper.clear().map(|()| reply::empty());
            cleared.map_err(not_about_the_strength)
        }
        Request::Security { switches } => {
            let key = keeper.security(switches.known());
            let security = key.map(|key| StoreSecurity::new(keeper.readers(), key));
            security
                .map(reply::security)
                .map_err(not_about_the_strength)
        }
        // An `unlock` has a thread of its own and does not come here.
        Request::Unlock { .. } => Err(ErrorCode::Unavailable),
    }
}

/// `delete`, `clear` and `security` are never refused for the strength, so an app is not told so by
/// a keeper's slip either.
fn not_about_the_strength(code: ErrorCode) -> ErrorCode {
    match code {
        ErrorCode::TooWeak | ErrorCode::NoHardware => ErrorCode::Unavailable,
        code => code,
    }
}

/// Whether a store that asks for `app_only` may use one with these readers.
pub(super) const fn passes_app_only(readers: Readers, is_simulator: bool) -> bool {
    matches!(readers, Readers::ThisApp) || is_simulator
}

/// Whether the store may be used at `strength` at all. `app_only` is judged first.
fn check_strength(keeper: &impl SecretKeeper, strength: Strength) -> Result<(), ErrorCode> {
    if strength.needs_app_only() && !passes_app_only(keeper.readers(), IS_SIMULATOR) {
        return Err(ErrorCode::TooWeak);
    }
    // Asked by its own question: a `security` of `Unknown` or `NotMade` says nothing about it.
    if strength.needs_hardware() && keeper.has_hardware()? != Hardware::Here {
        return Err(ErrorCode::NoHardware);
    }
    Ok(())
}

fn put(
    keeper: &impl SecretKeeper,
    is_wanted: &dyn Fn() -> bool,
    name: &str,
    secret: &Secret,
    strength: Strength,
) -> Result<Reply, ErrorCode> {
    check_strength(keeper, strength)?;
    match keeper.look(name)? {
        // To replace it would lose the newer secret to an older app.
        Kept::UnknownVersion => return Err(ErrorCode::UnknownVersion),
        Kept::Nothing if keeper.count()? >= MAX_SECRETS => return Err(ErrorCode::Full),
        Kept::Nothing | Kept::Secret => {}
    }
    if !is_wanted() {
        return Err(ErrorCode::Cancelled);
    }
    keeper.put(name, secret, strength)?;
    Ok(reply::empty())
}

fn get(keeper: &impl SecretKeeper, name: &str, strength: Strength) -> Result<Reply, ErrorCode> {
    check_strength(keeper, strength)?;
    let Some(found) = keeper.get(name, strength)? else {
        // An app reads "none" as a lost secret, so it is said only when a second question agrees.
        return match keeper.look(name)? {
            Kept::Nothing => Ok(reply::none()),
            Kept::Secret => Err(ErrorCode::Unavailable),
            Kept::UnknownVersion => Err(ErrorCode::UnknownVersion),
        };
    };
    if strength.needs_hardware() && found.kept_in() != KeptIn::Hardware {
        return Err(ErrorCode::TooWeak);
    }
    check_secret_size(found.secret().expose().len()).map_err(|_| ErrorCode::Corrupt)?;
    Ok(reply::found(found.secret()))
}
