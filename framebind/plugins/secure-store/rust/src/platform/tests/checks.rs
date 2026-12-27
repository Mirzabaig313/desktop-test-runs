//! The shared checks of a half: a good half passes them, and each kind of fault fails them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf};

use super::FakeKeeper;
use super::fake::{Entry, Store, lock};
use crate::platform::testing::{Bench, FakeSystem, Planted, check_half};
use crate::platform::{ErrorCode, SecureStoreEngine};

/// What is wrong with a half.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    Nothing,
    /// The wrapper drops `cancel`.
    NoCancel,
    /// The wrapper drops `close`.
    NoClose,
    /// Each half takes turns with itself alone.
    TurnsApart,
    /// The keeper reads what hardware protects as a basic secret.
    WrongStrength,
    /// A damaged secret is "nothing there", to a get and to a look.
    DamagedIsNone,
    /// A delete leaves what a newer version wrote.
    KeepsNewer,
}

/// A half as a platform crate writes it: it hands everything on to its engine.
struct Wrapper {
    engine: SecureStoreEngine<FakeKeeper>,
    fault: Fault,
}

impl PlatformHalf for Wrapper {
    fn channel(&self) -> Channel {
        self.engine.channel()
    }

    fn call(&self, call: HalfCall) {
        self.engine.call(call);
    }

    fn cancel(&self, id: u64) {
        if self.fault != Fault::NoCancel {
            self.engine.cancel(id);
        }
    }

    fn close(&self) {
        if self.fault != Fault::NoClose {
            self.engine.close();
        }
    }
}

struct System<const FAULT: usize> {
    bench: Bench,
    store: Arc<Mutex<Store>>,
    is_key_dead: Arc<AtomicBool>,
}

const FAULTS: [Fault; 7] = [
    Fault::Nothing,
    Fault::NoCancel,
    Fault::NoClose,
    Fault::TurnsApart,
    Fault::WrongStrength,
    Fault::DamagedIsNone,
    Fault::KeepsNewer,
];

impl<const FAULT: usize> FakeSystem for System<FAULT> {
    type Half = Wrapper;

    fn new() -> Self {
        System {
            bench: Bench::new(),
            store: Arc::default(),
            is_key_dead: Arc::default(),
        }
    }

    fn bench(&self) -> &Bench {
        &self.bench
    }

    fn half(&self) -> Wrapper {
        let fault = FAULTS[FAULT];
        let (bench, store) = (self.bench.clone(), Arc::clone(&self.store));
        let mut keeper = FakeKeeper::with_chip();
        keeper.store = Arc::clone(&self.store);
        keeper.is_key_dead = Arc::clone(&self.is_key_dead);
        keeper.on_call = Box::new(move |call| {
            bench.step();
            let has_newer = lock(&store)
                .kept
                .values()
                .any(|entry| *entry == Entry::Newer);
            if fault == Fault::KeepsNewer && call == "delete" && has_newer {
                return Err(ErrorCode::UnknownVersion);
            }
            Ok(())
        });
        let engine = if fault == Fault::TurnsApart {
            Bench::new().engine(keeper)
        } else {
            self.bench.engine(keeper)
        };
        Wrapper { engine, fault }
    }

    fn plant(&self, name: &str, secret: &[u8], planted: Planted) -> bool {
        let fault = FAULTS[FAULT];
        let entry = match planted {
            Planted::InSoftware if fault == Fault::WrongStrength => Entry::in_hardware(secret),
            Planted::InSoftware => Entry::basic(secret),
            Planted::InHardware => Entry::in_hardware(secret),
            Planted::WithoutItsKey => {
                self.is_key_dead.store(true, Ordering::SeqCst);
                Entry::in_hardware(secret)
            }
            Planted::Damaged if fault == Fault::DamagedIsNone => return true,
            Planted::Damaged => Entry::Damaged,
            Planted::OfAnUnknownVersion => Entry::Newer,
        };
        lock(&self.store).kept.insert(name.to_owned(), entry);
        true
    }

    fn holds(&self, name: &str) -> bool {
        lock(&self.store).kept.contains_key(name)
    }
}

#[test]
fn a_good_half_passes_the_checks() {
    check_half::<System<0>>();
}

#[test]
#[should_panic(expected = "`cancel` ends no wait")]
fn a_half_that_drops_a_cancel_fails() {
    check_half::<System<1>>();
}

#[test]
#[should_panic(expected = "`close` ends no wait")]
fn a_half_that_drops_a_close_fails() {
    check_half::<System<2>>();
}

#[test]
#[should_panic(expected = "a second half works beside a call of the first")]
fn halves_with_turns_of_their_own_fail() {
    check_half::<System<3>>();
}

#[test]
#[should_panic(expected = "reads a secret that is kept in software")]
fn a_keeper_that_overstates_the_strength_fails() {
    check_half::<System<4>>();
}

#[test]
#[should_panic(expected = "a get of Damaged is not as expected")]
fn a_keeper_that_hides_a_damaged_secret_fails() {
    check_half::<System<5>>();
}

#[test]
#[should_panic(expected = "a delete of OfAnUnknownVersion")]
fn a_delete_that_leaves_a_newer_secret_fails() {
    check_half::<System<6>>();
}
