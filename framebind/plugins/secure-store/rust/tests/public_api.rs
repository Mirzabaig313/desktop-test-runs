//! The recorded public surface of the secure store plugin crate, as `framebind-core`'s `public_api`
//! test records that crate's: a later change to it is a conscious one.

#[path = "../../../../crates/framebind-core/tests/surface/mod.rs"]
mod surface;

/// Every path the crate exports. A removed or renamed item fails to compile here; `surface` records
/// the methods, fields and variants too.
#[expect(
    unused_imports,
    reason = "a compile-time check that each public path still exists"
)]
mod paths {
    use framebind_plugin_secure_store::platform::testing::{
        Bench, FakeSystem, Planted, check_half,
    };
    use framebind_plugin_secure_store::platform::{
        CLEAR, DELETE, ErrorCode, FoundSecret, GET, Hardware, Kept, KeptIn, MAX_UNLOCK_THREADS,
        MAX_WORK_THREADS, PUT, SECURITY, SecretKeeper, SecureStoreEngine, Strength, UNLOCK,
        UnlockCancel,
    };
    use framebind_plugin_secure_store::{
        CALL_DEADLINE_MS, CHANNEL, KeyHolder, MAX_MESSAGE_BYTES, MAX_NAME_BYTES, MAX_SECRET_BYTES,
        MAX_SECRETS, Readers, Secret, SecureStore, SecureStoreError, StoreSecurity,
    };
}

#[test]
fn the_public_surface_is_recorded() {
    surface::check(env!("CARGO_MANIFEST_DIR"), "framebind-plugin-secure-store");
}
