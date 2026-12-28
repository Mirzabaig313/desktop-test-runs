use std::sync::{Arc, Mutex, PoisonError};

use framebind_core::plugin::CancelToken;
use framebind_plugin_secure_store::SecureStoreError::{self, KeyLost, NoHardware};
use framebind_plugin_secure_store::{Secret, SecureStore};

/// The names whose values a new sign-in gives back. A secret with no other copy does not belong
/// here: it stays until the user decides.
const NAMES: [&str; 1] = ["refresh-token"];

/// Made once on the UI thread, where the app builds its root. A worker thread gets a clone.
#[derive(Clone)]
struct Stores {
    basic: SecureStore,
    chip: SecureStore,
    /// Held through each `save`, so one that makes room for a new key does not delete what another
    /// has just stored.
    turn: Arc<Mutex<()>>,
}

impl Stores {
    fn new() -> Stores {
        let basic = SecureStore::any_strength();
        let chip = basic.clone().in_hardware();
        let turn = Arc::default();
        Stores { basic, chip, turn }
    }
}

/// On a worker thread, as `load` is.
fn save(
    stores: &Stores,
    name: &str,
    value: &[u8],
    cancel: &CancelToken,
) -> Result<(), SecureStoreError> {
    let _turn = stores.turn.lock().unwrap_or_else(PoisonError::into_inner);
    let Stores { basic, chip, .. } = stores;
    match chip.put(name, value, cancel) {
        // Keeping it the basic way is this app's own choice.
        Err(NoHardware) => basic.put(name, value, cancel),
        // The chip's key is gone. What the app can get again makes room for a new key. While
        // another secret still needs the old one, this put is `KeyLost` again.
        Err(KeyLost) => {
            for old in NAMES {
                if matches!(chip.get(old, cancel), Err(KeyLost)) {
                    chip.delete(old, cancel)?;
                }
            }
            chip.put(name, value, cancel)
        }
        other => other,
    }
}

fn load(
    stores: &Stores,
    name: &str,
    cancel: &CancelToken,
) -> Result<Option<Secret>, SecureStoreError> {
    match stores.chip.get(name, cancel) {
        Err(NoHardware) => stores.basic.get(name, cancel),
        other => other,
    }
}
