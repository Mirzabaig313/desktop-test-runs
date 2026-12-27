use std::sync::{Arc, Mutex, PoisonError};

use framebind_core::plugin::CancelToken;
use framebind_plugin_secure_store::SecureStoreError::{self, KeyLost, NoHardware, TooWeak};
use framebind_plugin_secure_store::{Secret, SecureStore};

/// Every name under the chip whose value this app can get again, here by a new sign-in. A secret
/// with no other copy is not in this list: it stays until the user decides.
const NAMES: [&str; 1] = ["refresh-token"];

/// Made once on the UI thread, where the app builds its root. A worker thread gets a clone.
#[derive(Clone)]
struct Stores {
    basic: SecureStore,
    chip: SecureStore,
    /// Held through each `save` and `load`, so no move puts an old value over a newer one.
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
    put(stores, name, value, cancel)
}

/// Called at each start. A secret that is still kept the basic way moves to the chip.
fn load(
    stores: &Stores,
    name: &str,
    cancel: &CancelToken,
) -> Result<Option<Secret>, SecureStoreError> {
    let _turn = stores.turn.lock().unwrap_or_else(PoisonError::into_inner);
    let Stores { basic, chip, .. } = stores;
    match chip.get(name, cancel) {
        Err(NoHardware) => basic.get(name, cancel),
        Err(TooWeak) => {
            let secret = basic.get(name, cancel)?;
            if let Some(value) = &secret {
                // If this fails, the basic one is still there, and the next start tries again.
                let _ = put(stores, name, value.expose(), cancel);
            }
            Ok(secret)
        }
        other => other,
    }
}

/// Only in the turn of `save` or `load`.
fn put(
    stores: &Stores,
    name: &str,
    value: &[u8],
    cancel: &CancelToken,
) -> Result<(), SecureStoreError> {
    let Stores { basic, chip, .. } = stores;
    match chip.put(name, value, cancel) {
        // No chip in this PC. To keep it the basic way is this app's own choice.
        Err(NoHardware) => basic.put(name, value, cancel),
        // The chip's key is gone, or the disk came from another PC. What hangs on the old key
        // cannot be read on this PC, so what the app can get again makes room for a new key. While
        // another secret still hangs on the old one, this put is `KeyLost` again.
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
