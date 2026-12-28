use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf, PluginError};
use framebind_plugin_secure_store::CHANNEL;
use framebind_plugin_secure_store::platform::SecureStoreEngine;

use crate::keeper::KeychainKeeper;

/// The secure store plugin's platform half on Apple systems, over the data protection keychain.
/// Register it with `AppConfig::platform_half`. The [crate docs](crate) say what it keeps, and when
/// it erases.
///
/// Off Apple systems every call is answered with `PluginError::Missing`, as if no half were
/// registered.
pub struct SecureStoreHalf {
    /// `None` where the platform has no keychain.
    engine: Option<SecureStoreEngine<KeychainKeeper>>,
}

impl SecureStoreHalf {
    /// The system is asked nothing until the first call.
    pub fn new() -> SecureStoreHalf {
        SecureStoreHalf::with_engine(system_keeper().map(SecureStoreEngine::new))
    }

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

#[cfg(target_vendor = "apple")]
fn system_keeper() -> Option<KeychainKeeper> {
    Some(KeychainKeeper::of_the_system())
}

#[cfg(not(target_vendor = "apple"))]
fn system_keeper() -> Option<KeychainKeeper> {
    None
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
    }
}

impl fmt::Debug for SecureStoreHalf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecureStoreHalf")
            .field("engine", &self.engine)
            .finish()
    }
}
