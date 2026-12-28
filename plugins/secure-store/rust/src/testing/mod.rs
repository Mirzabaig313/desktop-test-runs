//! A secure store in memory, for the tests of an app.
//!
//! **It protects nothing, so no release build has it:** the module exists only where the compiler
//! has debug assertions on, as in `cargo test` and `cargo run`. In a build without them, a line
//! that names it does not compile. For `cargo test --release`, set `debug-assertions = true` in a
//! profile that is only for tests.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_core::plugin::{PluginError, TestNative};
use zeroize::Zeroizing;

use crate::platform::request::Request;
use crate::platform::{
    ErrorCode, FoundSecret, Hardware, Kept, KeptIn, SecretKeeper, Strength, UnlockCancel, answer,
    check_strength, reply,
};
use crate::{CHANNEL, KeyHolder, Readers, Secret, SecureStoreError};

#[cfg(test)]
mod tests;

/// A secure store that keeps its secrets in memory. A clone is the same store.
///
/// It checks names, sizes and strengths as the platforms' stores do. Hardware never holds its key.
/// Each secret is wiped when it is replaced or deleted, and when the last clone drops.
///
/// ```
/// use std::thread;
///
/// use framebind_core::plugin::CancelToken;
/// use framebind_plugin_secure_store::testing::MemoryStore;
/// use framebind_plugin_secure_store::{Readers, SecureStore, SecureStoreError};
/// use framebind_test::TestApp;
///
/// let memory = MemoryStore::new(Readers::ThisApp);
/// memory.insert("token", b"of an earlier start");
///
/// // For a whole app: TestApp::with_native(root, |native| memory.answer_on(native)).
/// let mut app = TestApp::bare();
/// app.install_native(|native| memory.answer_on(native));
///
/// let store = app.update(SecureStore::app_only);
/// memory.refuse(Some(SecureStoreError::Locked));
/// let read = thread::spawn(move || store.get("token", &CancelToken::new()).err());
/// assert_eq!(read.join().unwrap(), Some(SecureStoreError::Locked));
/// ```
#[derive(Clone)]
pub struct MemoryStore {
    readers: Readers,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    /// A `Secret` wipes itself.
    secrets: BTreeMap<String, Secret>,
    refusal: Option<SecureStoreError>,
    after_storing: Option<SecureStoreError>,
}

impl MemoryStore {
    /// An empty store. `readers` is what its platform would say:
    /// [`ThisApp`](Readers::ThisApp) for a phone, and
    /// [`AnyProgramOfTheUser`](Readers::AnyProgramOfTheUser) for Linux and Windows, where a store of
    /// [`app_only`](crate::SecureStore::app_only) is [`TooWeak`](SecureStoreError::TooWeak).
    pub fn new(readers: Readers) -> MemoryStore {
        MemoryStore {
            readers,
            state: Arc::default(),
        }
    }

    /// Answers the plugin's calls on `native`, the fake native side of a test's app.
    pub fn answer_on(&self, native: &TestNative) {
        let store = self.clone();
        native.answer(CHANNEL.name(), move |method, payload| {
            store.answer(method, payload)
        });
    }

    /// Answers every call with `error` from now on, and stores nothing. `None` ends it.
    ///
    /// After [`Locked`](SecureStoreError::Locked) an [`unlock`](crate::SecureStore::unlock) works
    /// and ends it too, as when the user unlocks the store.
    pub fn refuse(&self, error: Option<SecureStoreError>) {
        self.lock().refusal = error;
    }

    /// Lets every put store its secret and then fail with `error`, as when the answer is lost.
    /// `None` ends it.
    ///
    /// # Panics
    ///
    /// With an error that no stored put has
    /// ([`may_have_stored`](SecureStoreError::may_have_stored)).
    pub fn fail_after_storing(&self, error: Option<SecureStoreError>) {
        assert!(
            error.is_none_or(SecureStoreError::may_have_stored),
            "no put stores its secret and fails with this error"
        );
        self.lock().after_storing = error;
    }

    /// Puts a secret there without the app, as an earlier start or another program would.
    pub fn insert(&self, name: &str, secret: &[u8]) {
        let secret = Secret::new(secret.to_vec().into());
        self.lock().secrets.insert(name.to_owned(), secret);
    }

    /// Takes a secret away without the app. Returns whether it was there.
    pub fn remove(&self, name: &str) -> bool {
        self.lock().secrets.remove(name).is_some()
    }

    /// A copy of the secret under `name`.
    pub fn secret(&self, name: &str) -> Option<Secret> {
        self.lock().secrets.get(name).map(copy)
    }

    /// The names in use, in order.
    pub fn names(&self) -> Vec<String> {
        self.lock().secrets.keys().cloned().collect()
    }

    fn answer(&self, method: u32, payload: &[u8]) -> Result<Vec<u8>, PluginError> {
        let request = Request::read(method, Zeroizing::new(payload.to_vec()))?;
        request.check()?;
        let keeper = Keeper(self.clone());
        if let Request::Put { switches, .. }
        | Request::Get { switches, .. }
        | Request::Unlock { switches } = &request
        {
            check_strength(&keeper, switches.known())?;
        }
        let is_unlock = matches!(request, Request::Unlock { .. });
        let refusal = self.lock().refusal;
        match refusal {
            Some(SecureStoreError::Locked) if is_unlock => self.refuse(None),
            Some(error) => return Err(as_answer(error)),
            None => {}
        }
        if is_unlock {
            return Ok(reply::empty().into_vec());
        }
        let is_put = matches!(request, Request::Put { .. });
        let reply = answer(&keeper, &|| true, request)?;
        match self.lock().after_storing {
            Some(error) if is_put => Err(as_answer(error)),
            _ => Ok(reply.into_vec()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for MemoryStore {
    /// Shows no name and no secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.lock();
        f.debug_struct("MemoryStore")
            .field("readers", &self.readers)
            .field("secrets", &state.secrets.len())
            .field("refusal", &state.refusal)
            .field("after_storing", &state.after_storing)
            .finish()
    }
}

/// The store as the plugin's engine asks it. Private, so that an app does not register it as its
/// platform half.
struct Keeper(MemoryStore);

/// `SecureStore` has judged the strength before each of these runs.
impl SecretKeeper for Keeper {
    fn readers(&self) -> Readers {
        self.0.readers
    }

    fn has_hardware(&self) -> Result<Hardware, ErrorCode> {
        Ok(Hardware::CertainlyNone)
    }

    fn security(&self, _: Strength) -> Result<KeyHolder, ErrorCode> {
        Ok(KeyHolder::Software)
    }

    fn look(&self, name: &str) -> Result<Kept, ErrorCode> {
        Ok(if self.0.lock().secrets.contains_key(name) {
            Kept::Secret
        } else {
            Kept::Nothing
        })
    }

    fn count(&self) -> Result<usize, ErrorCode> {
        Ok(self.0.lock().secrets.len())
    }

    fn put(&self, name: &str, secret: &Secret, _: Strength) -> Result<(), ErrorCode> {
        self.0.insert(name, secret.expose());
        Ok(())
    }

    fn get(&self, name: &str, _: Strength) -> Result<Option<FoundSecret>, ErrorCode> {
        let secret = self.0.secret(name);
        Ok(secret.map(|secret| FoundSecret::new(secret, KeptIn::Software)))
    }

    fn delete(&self, name: &str) -> Result<bool, ErrorCode> {
        Ok(self.0.remove(name))
    }

    fn clear(&self) -> Result<(), ErrorCode> {
        self.0.lock().secrets.clear();
        Ok(())
    }

    fn unlock(&self, _: Strength, _: &UnlockCancel) -> Result<(), ErrorCode> {
        Ok(())
    }
}

fn copy(secret: &Secret) -> Secret {
    Secret::new(secret.expose().to_vec().into())
}

/// The answer that the app reads as `error`.
fn as_answer(error: SecureStoreError) -> PluginError {
    let code = match error {
        SecureStoreError::Closed => return PluginError::HostGone,
        SecureStoreError::BadName => ErrorCode::BadName,
        SecureStoreError::Empty => ErrorCode::Empty,
        SecureStoreError::TooLarge => ErrorCode::TooLarge,
        SecureStoreError::Full => ErrorCode::Full,
        SecureStoreError::KeyLost => ErrorCode::KeyLost,
        SecureStoreError::Corrupt => ErrorCode::Corrupt,
        SecureStoreError::Unavailable => ErrorCode::Unavailable,
        SecureStoreError::Io => ErrorCode::Io,
        SecureStoreError::NotSigned => ErrorCode::NotSigned,
        SecureStoreError::TooWeak => ErrorCode::TooWeak,
        SecureStoreError::NoHardware => ErrorCode::NoHardware,
        SecureStoreError::Locked => ErrorCode::Locked,
        SecureStoreError::Refused => ErrorCode::Refused,
        SecureStoreError::UnknownVersion => ErrorCode::UnknownVersion,
        SecureStoreError::Busy => ErrorCode::Busy,
        SecureStoreError::TimedOut => ErrorCode::TimedOut,
        SecureStoreError::Cancelled => ErrorCode::Cancelled,
    };
    code.into()
}
