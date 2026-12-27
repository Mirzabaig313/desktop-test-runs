//! The secure store plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, over
//! the shared engine and the keychain.

use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf, PluginError};
use framebind_plugin_secure_store::CHANNEL;
use framebind_plugin_secure_store::platform::SecureStoreEngine;

use crate::keeper::KeychainKeeper;

/// The secure store plugin's platform half on Apple systems, over the data protection keychain. An
/// app registers it in its `app!` line with `AppConfig::platform_half`, beside the Rust half
/// `framebind_plugin_secure_store`. The crate docs say what it keeps, and when it erases.
///
/// Its channel is `framebind_plugin_secure_store::CHANNEL` itself, so its name, its flag and its
/// limit cannot drift from the Rust half's. `Debug` shows whether it works, never a name or a
/// secret.
///
/// Off Apple systems the half has no keychain, and every call is answered as with no half
/// (`PluginError::Missing`).
pub struct SecureStoreHalf {
    /// `None` where the platform has no keychain.
    engine: Option<SecureStoreEngine<KeychainKeeper>>,
}

impl SecureStoreHalf {
    /// A half over the system's keychain. It asks the system nothing until the first call.
    pub fn new() -> SecureStoreHalf {
        SecureStoreHalf::with_engine(system_keeper().map(SecureStoreEngine::new))
    }

    /// A half over `engine`; with `None` it answers every call `Missing`.
    pub(crate) fn with_engine(
        engine: Option<SecureStoreEngine<KeychainKeeper>>,
    ) -> SecureStoreHalf {
        SecureStoreHalf { engine }
    }
}

impl Default for SecureStoreHalf {
    fn default() -> SecureStoreHalf {
        SecureStoreHalf::new()
    }
}

/// The system's keychain.
#[cfg(target_vendor = "apple")]
fn system_keeper() -> Option<KeychainKeeper> {
    Some(KeychainKeeper::of_the_system())
}

/// None: this crate has a keychain on Apple systems only.
#[cfg(not(target_vendor = "apple"))]
fn system_keeper() -> Option<KeychainKeeper> {
    None
}

impl PlatformHalf for SecureStoreHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    /// The engine's: one call at a time.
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
    }
}

impl fmt::Debug for SecureStoreHalf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecureStoreHalf")
            .field("engine", &self.engine)
            .finish()
    }
}
