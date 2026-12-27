//! The entry for the `secure_store_blob` fuzz target in `fuzz/`: a thin function that takes bytes
//! and runs the crate-private reader of a secret's file on Windows, over the stand-in for Windows'
//! encryption. The module exists only when cargo-fuzz builds with `--cfg fuzzing`, so the
//! public-API list and the stable build never see it.

use framebind_plugin_secure_store::MAX_SECRET_BYTES;
use framebind_plugin_secure_store::platform::ErrorCode;

use crate::blob::stand_in::StandIn;
use crate::blob::{Owner, open, seal};

/// Reads `bytes` as the file of the secret `token` of the app `com.example.app`.
/// `fuzz/seed-secure-store-blobs.sh` writes the seeds.
///
/// A file that opens is the one that a put writes for the same secret, byte for byte, and its
/// secret has 1 to `MAX_SECRET_BYTES` bytes. Only a file with a version above 1, or with version 1
/// and a kind above 1, is a newer app's; every other one that does not open is damaged.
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
            // Checked byte by byte here, not with the reader's own rule.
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
