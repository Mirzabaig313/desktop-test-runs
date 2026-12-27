//! The checks that every platform half runs, over the fake keyring of each kind.

use std::marker::PhantomData;
use std::sync::Arc;

use framebind_plugin_secure_store::platform::testing::{Bench, FakeSystem, Planted, check_half};

use super::fake::{FakeKeyring, Ring};
use super::fixture::TestBus;
use super::{APP, PATIENT, ServiceKeeper, app, link};
use crate::SecureStoreHalf;
use crate::service::link::Link;

/// The kind of keyring.
trait Kind: 'static {
    fn ring() -> Ring;
}

struct Gnome;
struct KWallet;
struct KeePassXc;

impl Kind for Gnome {
    fn ring() -> Ring {
        Ring::gnome()
    }
}

impl Kind for KWallet {
    fn ring() -> Ring {
        Ring::kwallet()
    }
}

impl Kind for KeePassXc {
    fn ring() -> Ring {
        Ring::keepassxc()
    }
}

/// A private bus with a keyring on it. The halves over it share one link, as those of a process do.
struct System<K> {
    keyring: FakeKeyring,
    link: Arc<Link>,
    bench: Bench,
    _bus: TestBus,
    _kind: PhantomData<K>,
}

impl<K: Kind> FakeSystem for System<K> {
    type Half = SecureStoreHalf;

    fn new() -> System<K> {
        let bus = TestBus::start();
        let bench = Bench::new();
        System {
            keyring: FakeKeyring::serve(&bus.address, K::ring(), &bench),
            link: link(&bus),
            bench,
            _bus: bus,
            _kind: PhantomData,
        }
    }

    fn bench(&self) -> &Bench {
        &self.bench
    }

    fn half(&self) -> SecureStoreHalf {
        let keeper = ServiceKeeper::over(app(APP), &self.link, PATIENT);
        let on_close = keeper.on_close();
        SecureStoreHalf::with_engine(Some((self.bench.engine(keeper), on_close)))
    }

    /// The service keeps the key and the form of an item, so the half meets no lost key and no
    /// newer form. A damaged item is one with no bytes.
    fn plant(&self, name: &str, secret: &[u8], planted: Planted) -> bool {
        let secret = match planted {
            Planted::InSoftware => secret,
            Planted::Damaged => &[],
            _ => return false,
        };
        self.keyring.with(|ring| ring.plant(0, APP, name, secret));
        true
    }

    fn holds(&self, name: &str) -> bool {
        self.keyring
            .with(|ring| ring.items().any(|item| item.attributes["name"] == name))
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn gnome_keyring_passes_the_shared_checks() {
    check_half::<System<Gnome>>();
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn kwallet_passes_the_shared_checks() {
    check_half::<System<KWallet>>();
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn keepassxc_passes_the_shared_checks() {
    check_half::<System<KeePassXc>>();
}
