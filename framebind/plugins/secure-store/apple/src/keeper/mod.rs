//! The keychain as the engine's keeper.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::{
    ErrorCode, FoundSecret, Hardware, Kept, KeptIn, KeyHolder, Readers, SecretKeeper, Strength,
    UnlockCancel,
};

use crate::bundle::BundleFacts;
#[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
use crate::first_run::FirstRun;
use crate::items::{Items, Keychain, Service};

/// What the program runs on. The compiler decides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Machine {
    /// An iPhone or a Mac: the Secure Enclave holds the keychain's keys.
    Device,
    /// The simulator, whose keychain is a file of the Mac's user.
    Simulator,
}

impl Machine {
    #[cfg(target_vendor = "apple")]
    const THIS: Machine = if cfg!(target_abi = "sim") {
        Machine::Simulator
    } else {
        Machine::Device
    };
}

/// Whether the keychain has said that this app has access.
#[cfg(target_vendor = "apple")]
static HAS_ACCESS: AtomicBool = AtomicBool::new(false);

/// The app's items, behind the engine.
///
/// Every call but `readers` asks which app this is first, so an app extension is refused before
/// anything of the app's is touched. On an iPhone the first-run rule comes next, before the call's
/// own question.
pub(crate) struct KeychainKeeper {
    pub(crate) keychain: Arc<dyn Keychain>,
    pub(crate) machine: Machine,
    /// Read once, at the first call.
    pub(crate) read_bundle: Box<dyn Fn() -> BundleFacts + Send + Sync>,
    pub(crate) service: OnceLock<Option<Service>>,
    /// The process's, which every half of the app shares.
    pub(crate) has_access: &'static AtomicBool,
    /// `None` for an iPhone app on a Mac, and in the tests of a Mac, where the rule is not
    /// compiled.
    #[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
    pub(crate) first_run: Option<FirstRun>,
}

impl KeychainKeeper {
    /// Over the system's keychain and the main bundle. It asks nothing until the first call.
    #[cfg(target_vendor = "apple")]
    pub(crate) fn of_the_system() -> KeychainKeeper {
        KeychainKeeper {
            keychain: Arc::new(crate::keychain::SystemKeychain),
            machine: Machine::THIS,
            read_bundle: Box::new(crate::bundle::main_bundle),
            service: OnceLock::new(),
            has_access: &HAS_ACCESS,
            #[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
            first_run: FirstRun::of_the_app(),
            #[cfg(all(not(all(target_os = "ios", not(target_abi = "macabi"))), test))]
            first_run: None,
        }
    }

    fn service(&self) -> Result<&Service, ErrorCode> {
        let service = self.service.get_or_init(|| (self.read_bundle)().service());
        service.as_ref().ok_or(ErrorCode::Unavailable)
    }

    /// The app's items, once a new install of the app starts with none.
    fn items(&self) -> Result<Items<'_>, ErrorCode> {
        let items = Items::new(&*self.keychain, self.service()?, self.has_access);
        #[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
        if let Some(first_run) = &self.first_run {
            first_run.finish(&items)?;
        }
        Ok(items)
    }
}

impl SecretKeeper for KeychainKeeper {
    fn readers(&self) -> Readers {
        match self.machine {
            Machine::Device => Readers::ThisApp,
            Machine::Simulator => Readers::AnyProgramOfTheUser,
        }
    }

    fn has_hardware(&self) -> Result<Hardware, ErrorCode> {
        self.service()?;
        Ok(match self.machine {
            Machine::Device => Hardware::Here,
            Machine::Simulator => Hardware::CertainlyNone,
        })
    }

    /// Asks the keychain too, so an app that gets none hears it from this call as from the others.
    fn security(&self, _: Strength) -> Result<KeyHolder, ErrorCode> {
        self.items()?.check_access()?;
        Ok(match self.machine {
            Machine::Device => KeyHolder::SecureEnclave,
            Machine::Simulator => KeyHolder::Unknown,
        })
    }

    fn look(&self, name: &str) -> Result<Kept, ErrorCode> {
        self.items()?.look(name)
    }

    fn count(&self) -> Result<usize, ErrorCode> {
        self.items()?.count()
    }

    fn put(&self, name: &str, secret: &Secret, _: Strength) -> Result<(), ErrorCode> {
        let items = self.items()?;
        #[cfg(any(all(target_os = "ios", not(target_abi = "macabi")), test))]
        if let Some(first_run) = &self.first_run {
            first_run.prepare_a_put(&items)?;
        }
        items.put(name, secret)
    }

    fn get(&self, name: &str, _: Strength) -> Result<Option<FoundSecret>, ErrorCode> {
        let kept_in = match self.machine {
            Machine::Device => KeptIn::Hardware,
            Machine::Simulator => KeptIn::Software,
        };
        let found = self.items()?.get(name)?;
        Ok(found.map(|secret| FoundSecret::new(secret, kept_in)))
    }

    fn delete(&self, name: &str) -> Result<bool, ErrorCode> {
        self.items()?.delete(name)
    }

    fn clear(&self) -> Result<(), ErrorCode> {
        self.items()?.clear()
    }

    /// Nothing is to be shown here: it says whether the keychain answers.
    fn unlock(&self, _: Strength, _: &UnlockCancel) -> Result<(), ErrorCode> {
        self.items()?.check_access()
    }
}

#[cfg(test)]
mod tests;
