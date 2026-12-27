//! The keeper over a keyring that the test serves on a private `dbus-daemon`. All but those with no
//! bus are ignored by default; run them on Linux with
//! `cargo test -p framebind-plugin-secure-store-desktop -- --include-ignored`.

use std::sync::Arc;

use framebind_core::plugin::PluginError;
use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::testing::Bench;
use framebind_plugin_secure_store::platform::{ErrorCode, SecretKeeper, Strength, UNLOCK};
use framebind_test::plugin::half::{CallTicket, HalfDriver};

#[path = "../../../../../../crates/framebind-portal/tests/fixture/mod.rs"]
mod fixture;

mod connection;
mod fake;
mod hostile;
mod prompts;
mod real;
mod search;
mod shared;
mod writing;

use fake::{FakeKeyring, Ring};
use fixture::TestBus;

use super::link::Link;
use super::{Bounds, ServiceKeeper};
use crate::SecureStoreHalf;
use crate::app_id::AppId;

const APP: &str = "org.example.app";
const ANY: Strength = Strength::any_strength();

/// Longer than any answer of the fake's takes, so that a slow machine fails no test.
const PATIENT: Bounds = Bounds {
    step_ms: 10_000,
    prompt_ms: 10_000,
    call_ms: 60_000,
};

/// A step that a test waits out.
const SHORT_MS: u32 = 100;

fn app(id: &str) -> AppId {
    AppId::new(id).expect("the id is good")
}

fn link(bus: &TestBus) -> Arc<Link> {
    Arc::new(Link::new(bus.bus()))
}

/// A keeper of [`APP`] on a link of its own.
fn keeper(bus: &TestBus) -> ServiceKeeper {
    ServiceKeeper::over(app(APP), &link(bus), PATIENT)
}

/// A private bus with `ring` on it, and a keeper.
fn served(ring: Ring) -> (TestBus, FakeKeyring, ServiceKeeper) {
    served_within(ring, PATIENT)
}

fn served_within(ring: Ring, bounds: Bounds) -> (TestBus, FakeKeyring, ServiceKeeper) {
    let bus = TestBus::start();
    let keyring = FakeKeyring::serve(&bus.address, ring, &Bench::new());
    let keeper = ServiceKeeper::over(app(APP), &link(&bus), bounds);
    (bus, keyring, keeper)
}

fn secret(bytes: &[u8]) -> Secret {
    Secret::new(bytes.to_vec().into())
}

/// The bytes that the keeper finds under `name`.
fn get(keeper: &ServiceKeeper, name: &str) -> Result<Option<Vec<u8>>, ErrorCode> {
    let found = keeper.get(name, ANY)?;
    Ok(found.map(|found| found.secret().expose().to_vec()))
}

fn put(keeper: &ServiceKeeper, name: &str, bytes: &[u8]) -> Result<(), ErrorCode> {
    keeper.put(name, &secret(bytes), ANY)
}

fn found(bytes: &[u8]) -> Result<Option<Vec<u8>>, ErrorCode> {
    Ok(Some(bytes.to_vec()))
}

/// A host's threads over a half with `keeper`, which takes no turns with another test's.
fn driver(keeper: ServiceKeeper) -> HalfDriver {
    let on_close = keeper.on_close();
    let engine = Bench::new().engine(keeper);
    HalfDriver::new(Arc::new(SecureStoreHalf::with_engine(Some((
        engine, on_close,
    )))))
}

/// An `unlock` of a store of any strength, as it comes over the wire.
fn unlock(driver: &HalfDriver) -> CallTicket {
    driver.call(UNLOCK, vec![1, 0])
}

/// What an `unlock` was answered: the code, if it failed.
fn unlock_answer(ticket: &CallTicket) -> Result<(), i32> {
    match ticket.answer() {
        Ok(reply) => {
            assert_eq!(reply, [1], "the version alone");
            Ok(())
        }
        Err(PluginError::Plugin { code, .. }) => Err(code),
        Err(other) => panic!("no answer of the half's: {other:?}"),
    }
}

/// The code on the wire.
fn code(code: ErrorCode) -> i32 {
    match PluginError::from(code) {
        PluginError::Plugin { code, .. } => code,
        other => panic!("an error code is the plugin's: {other:?}"),
    }
}
