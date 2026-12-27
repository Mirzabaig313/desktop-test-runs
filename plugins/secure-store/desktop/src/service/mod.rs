//! The user's keyring as the engine's keeper: the Secret Service, `org.freedesktop.secrets` on the
//! session bus, through `zbus`. GNOME Keyring, KWallet and KeePassXC offer it.
//!
//! - [`link`]: the one connection of the process, its session with the service, and what is done
//!   when either is lost.
//! - [`line`]: one call on the bus, its bound, and whose answer counts.
//! - [`prompt`]: a window of the service's, run and dismissed.
//! - [`items`]: what is kept, found, stored and deleted.
//! - [`unlock`]: the one call that is made to show a window.
//!
//! What an answer means is in [`service_rules`](crate::service_rules).
//!
//! **Lost connections.** A connection that the bus closed and a service that left are found by the
//! call that uses them. It goes on once more from its start, on a new connection and a new session.
//! A service can have unlocked an item for the old connection alone: the new one finds it locked,
//! and the call is `Locked`.

use std::sync::Arc;

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::{
    ErrorCode, FoundSecret, Hardware, Kept, KeptIn, KeyHolder, Readers, SecretKeeper, Strength,
    UnlockCancel,
};
use framebind_portal::within;

use crate::app_id::AppId;
use crate::half::OnClose;

mod items;
mod line;
mod link;
mod prompt;
mod stop;
mod unlock;

#[cfg(test)]
mod tests;

use items::Keyring;
use line::Failure;
use link::{Link, Share};
use stop::Stop;

/// The longest one step waits, in milliseconds: the connection, or one call on the bus with its
/// answer. Past it the call has timed out, and a put may have stored.
const MAX_SERVICE_CALL_MS: u32 = 5_000;

/// The longest a put or a delete lets the service's prompt run, in milliseconds. KeePassXC gives
/// one for every new and every deleted item, also when it has nothing to ask. One that asks the
/// user is dismissed at this bound.
const MAX_CREATE_PROMPT_MS: u32 = 2_000;

/// The longest a call runs in all, in milliseconds, but for an `unlock`. The app waits 10,000 ms at
/// most; a service that answers each of many steps slowly would hold back every later call.
const MAX_STORE_CALL_MS: u32 = 15_000;

/// How often a call begins: once, and once more after the connection or the service was lost.
const MAX_TRIES: usize = 2;

/// The time limits, or a test's own.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    step_ms: u32,
    prompt_ms: u32,
    call_ms: u32,
}

impl Bounds {
    const OF_THE_SYSTEM: Bounds = Bounds {
        step_ms: MAX_SERVICE_CALL_MS,
        prompt_ms: MAX_CREATE_PROMPT_MS,
        call_ms: MAX_STORE_CALL_MS,
    };
}

/// What a call did before it was cut off or began again.
#[derive(Default)]
struct Progress {
    /// A put handed the secret to the service, which may have stored it.
    may_have_stored: bool,
    /// A delete found an item and had it deleted.
    has_deleted: bool,
}

/// The app's items in the user's keyring.
pub(crate) struct ServiceKeeper {
    app: AppId,
    share: Arc<Share>,
    bounds: Bounds,
}

impl ServiceKeeper {
    /// Over the user's session bus. It connects to nothing until the first call.
    pub(crate) fn of_the_system(app: AppId) -> ServiceKeeper {
        ServiceKeeper::over(app, &Link::of_the_process(), Bounds::OF_THE_SYSTEM)
    }

    fn over(app: AppId, link: &Arc<Link>, bounds: Bounds) -> ServiceKeeper {
        ServiceKeeper {
            app,
            share: Arc::new(link.join()),
            bounds,
        }
    }

    /// What the half calls as it closes: the connection ends with the last half that shares it. It
    /// waits for nothing.
    pub(crate) fn on_close(&self) -> OnClose {
        let share = Arc::clone(&self.share);
        Box::new(move || share.close())
    }

    /// Runs `work` in the time of one call.
    fn run<T>(
        &self,
        work: impl AsyncFn(&mut Keyring, &mut Progress) -> Result<T, Failure>,
    ) -> Result<T, ErrorCode> {
        let mut progress = Progress::default();
        let all = within(self.bounds.call_ms, self.tries(&mut progress, &work));
        let result = framebind_portal::block_on(all).unwrap_or_else(|| {
            // Cut off anywhere, so with a rule of a prompt's left on the bus, or a message half
            // sent.
            self.share.link().forget();
            Err(Failure::TimedOut)
        });
        result.map_err(|failure| match failure.code() {
            // The other codes promise that the old secret is still there.
            code if progress.may_have_stored && code != ErrorCode::TimedOut => {
                ErrorCode::Unavailable
            }
            code => code,
        })
    }

    /// `work`'s value, begun once more when the connection or the service was lost.
    async fn tries<T>(
        &self,
        progress: &mut Progress,
        work: &impl AsyncFn(&mut Keyring, &mut Progress) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let mut result = Err(Failure::Lost);
        for _ in 0..MAX_TRIES {
            result = self.one_try(progress, work).await;
            if !matches!(result, Err(Failure::Lost)) {
                break;
            }
        }
        result
    }

    async fn one_try<T>(
        &self,
        progress: &mut Progress,
        work: &impl AsyncFn(&mut Keyring, &mut Progress) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let mut keyring = Keyring::open(self.share.link(), self.app.as_str(), self.bounds).await?;
        let result = work(&mut keyring, progress).await;
        if matches!(result, Err(Failure::Lost)) {
            keyring.give_up();
        }
        result
    }
}

impl SecretKeeper for ServiceKeeper {
    /// Any program of the user can ask the service for any item while the keyring is open.
    fn readers(&self) -> Readers {
        Readers::AnyProgramOfTheUser
    }

    /// The service keeps its key by the user's password.
    fn has_hardware(&self) -> Result<Hardware, ErrorCode> {
        Ok(Hardware::CertainlyNone)
    }

    /// The service does not say, and a keyring with an empty password is on disk unencrypted. It is
    /// asked all the same, so that an app with no keyring hears it from this call too.
    fn security(&self, _: Strength) -> Result<KeyHolder, ErrorCode> {
        self.run(async |keyring, _| keyring.collections().await.map(|_| ()))?;
        Ok(KeyHolder::Unknown)
    }

    fn look(&self, name: &str) -> Result<Kept, ErrorCode> {
        self.run(async |keyring, _| keyring.look(name).await)
    }

    fn count(&self) -> Result<usize, ErrorCode> {
        self.run(async |keyring, _| keyring.count().await)
    }

    fn put(&self, name: &str, secret: &Secret, _: Strength) -> Result<(), ErrorCode> {
        self.run(async |keyring, progress| keyring.put(name, secret, progress).await)
    }

    fn get(&self, name: &str, _: Strength) -> Result<Option<FoundSecret>, ErrorCode> {
        let found = self.run(async |keyring, _| keyring.get(name).await)?;
        Ok(found.map(|secret| FoundSecret::new(secret, KeptIn::Software)))
    }

    fn delete(&self, name: &str) -> Result<bool, ErrorCode> {
        self.run(async |keyring, progress| keyring.delete(name, progress).await)
    }

    fn clear(&self) -> Result<(), ErrorCode> {
        self.run(async |keyring, _| keyring.clear().await)
    }

    /// It has no time limit in all: a prompt waits for the user.
    fn unlock(&self, _: Strength, cancel: &UnlockCancel) -> Result<(), ErrorCode> {
        let stop = Arc::new(Stop::default());
        let fired = Arc::clone(&stop);
        cancel.on_cancel(move || fired.fire());
        let work = async |keyring: &mut Keyring, _: &mut Progress| keyring.unlock(&stop).await;
        let result = framebind_portal::block_on(self.tries(&mut Progress::default(), &work));
        result.map_err(Failure::code)
    }
}
