//! Entry points of the `secure_store_blob` and `keyring_answer` fuzz targets in `fuzz/`. Built only
//! with `--cfg fuzzing`.

use framebind_plugin_secure_store::MAX_SECRET_BYTES;
use framebind_plugin_secure_store::platform::ErrorCode;

use crate::blob::stand_in::StandIn;
use crate::blob::{Owner, open, seal};
#[cfg(target_os = "linux")]
pub use crate::service::fuzz_entry::keyring_answer;

/// Reads `bytes` as the file of the secret `token` of the app `com.example.app`. A file that opens
/// has to be the one that a put writes for the same secret, byte for byte. Only a file with a
/// version above 1, or with version 1 and a kind above 1, is a newer app's; every other one that
/// does not open is damaged. `fuzz/seed-secure-store-blobs.sh` writes the seeds.
pub fn secure_store_blob(bytes: &[u8]) {
    let owner = Owner {
        app: "com.example.app",
        name: "token",
    };
    match open(&StandIn, owner, bytes) {
        Ok(secret) => {
            assert!((1..=MAX_SECRET_BYTES).contains(&secret.expose().len()));
            let written = seal(&StandIn, owner, &secret);
            assert_eq!(written.ok().as_deref(), Some(bytes));
        }
        Err(answer) => {
            // Does not use the reader's own rule, so a fault in that rule shows.
            let is_newer = match bytes {
                [1, kind, ..] => *kind > 1,
                [version, ..] => *version > 1,
                [] => false,
            };
            let expected = if is_newer {
                ErrorCode::UnknownVersion
            } else {
                ErrorCode::Corrupt
            };
            assert_eq!(answer, expected);
        }
    }
}
