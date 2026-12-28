use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf, PluginError};
use framebind_plugin_secure_store::CHANNEL;
use framebind_plugin_secure_store::platform::SecureStoreEngine;

use crate::app_id::{AppId, AppIdError};
#[cfg(target_os = "windows")]
use crate::blob_keeper::BlobKeeper as Keeper;
#[cfg(target_os = "linux")]
use crate::service::ServiceKeeper as Keeper;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
use no_store::NoStore as Keeper;

/// The secure store plugin's platform half on desktop systems: over the user's keyring on Linux,
/// and over files that Windows encrypts for the signed-in user on Windows. Register it with
/// `AppConfig::platform_half`. The [crate docs](crate) say what it keeps, and who can read it.
///
/// On every other system there is no store, and every call is answered with `PluginError::Missing`,
/// as if no half were registered.
pub struct SecureStoreHalf {
    /// `None` where this crate has no store.
    engine: Option<SecureStoreEngine<Keeper>>,
    on_close: OnClose,
}

/// Runs in the half's `close` and again in its drop, on the thread that every half shares, so it
/// must not wait.
pub(crate) type OnClose = Box<dyn Fn() + Send + Sync>;

impl SecureStoreHalf {
    /// A half for the app with the id `app_id`, the one that its window has. The system is asked
    /// nothing until the first call.
    ///
    /// The id keeps the app's secrets apart from those of other apps. It is used in lower case, so
    /// two ids that differ only in case are one app. Under a changed id none of the old secrets is
    /// found.
    ///
    /// # Errors
    ///
    /// [`AppIdError::Invalid`] for an id that no window can have.
    pub fn new(app_id: &str) -> Result<SecureStoreHalf, AppIdError> {
        let app = AppId::new(app_id)?;
        Ok(SecureStoreHalf::with_engine(system_engine(app)))
    }

    pub(crate) fn with_engine(
        engine: Option<(SecureStoreEngine<Keeper>, OnClose)>,
    ) -> SecureStoreHalf {
        let (engine, on_close) = match engine {
            Some((engine, on_close)) => (Some(engine), on_close),
            None => (None, Box::new(|| {}) as OnClose),
        };
        SecureStoreHalf { engine, on_close }
    }
}

#[cfg(target_os = "linux")]
fn system_engine(app: AppId) -> Option<(SecureStoreEngine<Keeper>, OnClose)> {
    let keeper = Keeper::of_the_system(app);
    let on_close = keeper.on_close();
    Some((SecureStoreEngine::new(keeper), on_close))
}

#[cfg(target_os = "windows")]
fn system_engine(app: AppId) -> Option<(SecureStoreEngine<Keeper>, OnClose)> {
    let find_base = Box::new(crate::win32::dpapi::local_app_data);
    let keeper = Keeper::new(app, find_base, Box::new(crate::win32::dpapi::Dpapi));
    // The keeper holds nothing between two calls.
    Some((SecureStoreEngine::new(keeper), Box::new(|| {})))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn system_engine(_: AppId) -> Option<(SecureStoreEngine<Keeper>, OnClose)> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod no_store {
    use framebind_plugin_secure_store::Secret;
    use framebind_plugin_secure_store::platform::{
        ErrorCode, FoundSecret, Hardware, Kept, KeyHolder, Readers, SecretKeeper, Strength,
        UnlockCancel,
    };

    /// No value of it exists.
    pub(crate) enum NoStore {}

    impl SecretKeeper for NoStore {
        fn readers(&self) -> Readers {
            match *self {}
        }

        fn has_hardware(&self) -> Result<Hardware, ErrorCode> {
            match *self {}
        }

        fn security(&self, _: Strength) -> Result<KeyHolder, ErrorCode> {
            match *self {}
        }

        fn look(&self, _: &str) -> Result<Kept, ErrorCode> {
            match *self {}
        }

        fn count(&self) -> Result<usize, ErrorCode> {
            match *self {}
        }

        fn put(&self, _: &str, _: &Secret, _: Strength) -> Result<(), ErrorCode> {
            match *self {}
        }

        fn get(&self, _: &str, _: Strength) -> Result<Option<FoundSecret>, ErrorCode> {
            match *self {}
        }

        fn delete(&self, _: &str) -> Result<bool, ErrorCode> {
            match *self {}
        }

        fn clear(&self) -> Result<(), ErrorCode> {
            match *self {}
        }

        fn unlock(&self, _: Strength, _: &UnlockCancel) -> Result<(), ErrorCode> {
            match *self {}
        }
    }
}

impl PlatformHalf for SecureStoreHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    fn concurrency(&self) -> usize {
        self.engine
            .as_ref()
            .map_or(1, |engine| engine.concurrency())
    }

    fn call(&self, call: HalfCall) {
        match &self.engine {
            Some(engine) => engine.call(call),
            None => call.reply(Err(PluginError::Missing)),
        }
    }

    fn cancel(&self, id: u64) {
        if let Some(engine) = &self.engine {
            engine.cancel(id);
        }
    }

    fn close(&self) {
        if let Some(engine) = &self.engine {
            engine.close();
        }
        (self.on_close)();
    }
}

/// A half that no host closed gives its connection back too.
impl Drop for SecureStoreHalf {
    fn drop(&mut self) {
        (self.on_close)();
    }
}

impl fmt::Debug for SecureStoreHalf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecureStoreHalf")
            .field("engine", &self.engine)
            .finish_non_exhaustive()
    }
}
