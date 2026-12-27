//! The example of the crate's docs, over the engine and a fake keeper: the same text that the docs
//! show.

use std::sync::atomic::{AtomicBool, Ordering};

use framebind_test::TestApp;

use super::wait_for;
use crate::CHANNEL;
use crate::platform::ErrorCode;
use crate::platform::tests::fake::{Entry, Store, lock};
use crate::platform::tests::{FakeKeeper, Rig, rig};

include!("../doc_example.rs");

/// The other example, whose names would meet those of the first.
mod key_example {
    include!("../doc_key_example.rs");

    fn answer(key: Key) -> Option<bool> {
        match key {
            Key::Ready(key) => Some(key.expose().len() == 32),
            Key::Lost => Some(false),
            Key::FirstStart => None,
        }
    }

    pub(super) fn ask(store: &SecureStore, opens_data: Option<OpensData<'_>>) -> Option<bool> {
        answer(data_key(store, opens_data, &CancelToken::new()).expect("the store answers"))
    }
}

/// An app whose stores reach the engine over `keeper`.
struct Pc {
    _app: TestApp,
    stores: Stores,
    store: Arc<Mutex<Store>>,
}

fn pc(keeper: FakeKeeper) -> Pc {
    let Rig { driver, store, .. } = rig(keeper);
    let mut app = TestApp::bare();
    // The driver runs the engine on threads of its own, and the call waits for its answer here.
    app.install_native(move |native| {
        native.answer(CHANNEL.name(), move |method, payload| {
            driver.call(method, payload.to_vec()).answer()
        });
    });
    let stores = app.update(Stores::new);
    Pc {
        _app: app,
        stores,
        store,
    }
}

impl Pc {
    fn save(&self, name: &'static str, value: &'static [u8]) -> Result<(), SecureStoreError> {
        let stores = self.stores.clone();
        wait_for(&self.stores.basic, move |_| {
            save(&stores, name, value, &CancelToken::new())
        })
    }

    fn load(&self, name: &'static str) -> Result<Option<Vec<u8>>, SecureStoreError> {
        let stores = self.stores.clone();
        wait_for(&self.stores.basic, move |_| {
            let secret = load(&stores, name, &CancelToken::new())?;
            Ok(secret.map(|secret| secret.expose().to_vec()))
        })
    }

    fn entry(&self, name: &str) -> Option<Entry> {
        lock(&self.store).kept.get(name).cloned()
    }
}

const TOKEN: &str = NAMES[0];

#[test]
fn the_docs_example_uses_the_chip() {
    let pc = pc(FakeKeeper::with_chip());
    assert_eq!(pc.load(TOKEN), Ok(None));
    assert_eq!(pc.save(TOKEN, b"one"), Ok(()));
    assert_eq!(pc.entry(TOKEN), Some(Entry::in_hardware(b"one")));
    assert_eq!(pc.load(TOKEN), Ok(Some(b"one".to_vec())));
}

#[test]
fn the_docs_example_survives_a_cleared_chip() {
    let is_key_dead = Arc::new(AtomicBool::new(false));
    let mut keeper = FakeKeeper::with_chip().holding("settings-key", Entry::basic(b"basic"));
    keeper.is_key_dead = Arc::clone(&is_key_dead);
    let pc = pc(keeper);
    assert_eq!(pc.save(TOKEN, b"old"), Ok(()));
    is_key_dead.store(true, Ordering::SeqCst);
    assert_eq!(pc.load(TOKEN).err(), Some(KeyLost));
    assert_eq!(pc.entry(TOKEN), Some(Entry::in_hardware(b"old")), "kept");
    // The user signs in again.
    assert_eq!(pc.save(TOKEN, b"new"), Ok(()));
    assert_eq!(pc.load(TOKEN), Ok(Some(b"new".to_vec())));
    assert_eq!(pc.entry(TOKEN), Some(Entry::in_hardware(b"new")));
    let basic = Some(Entry::basic(b"basic"));
    assert_eq!(pc.entry("settings-key"), basic, "the basic one stays");
}

#[test]
fn the_example_keeps_a_secret_with_no_copy() {
    // One that is not in `NAMES` stays, and every save is refused until the user decides.
    let is_key_dead = Arc::new(AtomicBool::new(false));
    let mut keeper = FakeKeeper::with_chip().holding("only-copy", Entry::in_hardware(b"x"));
    keeper.is_key_dead = Arc::clone(&is_key_dead);
    let pc = pc(keeper);
    assert_eq!(pc.save(TOKEN, b"old"), Ok(()));
    is_key_dead.store(true, Ordering::SeqCst);
    assert_eq!(pc.save(TOKEN, b"new"), Err(KeyLost));
    assert_eq!(pc.entry("only-copy"), Some(Entry::in_hardware(b"x")));
}

#[test]
fn the_docs_example_moves_a_basic_secret() {
    let pc = pc(FakeKeeper::with_chip().holding(TOKEN, Entry::basic(b"one")));
    assert_eq!(pc.load(TOKEN), Ok(Some(b"one".to_vec())));
    assert_eq!(pc.entry(TOKEN), Some(Entry::in_hardware(b"one")));
    assert_eq!(pc.load(TOKEN), Ok(Some(b"one".to_vec())));
}

#[test]
fn a_failed_move_keeps_the_basic_secret() {
    let keeper = FakeKeeper::with_chip().holding(TOKEN, Entry::basic(b"one"));
    let pc = pc(keeper.when("put", || Err(ErrorCode::Unavailable)));
    assert_eq!(pc.load(TOKEN), Ok(Some(b"one".to_vec())));
    assert_eq!(pc.entry(TOKEN), Some(Entry::basic(b"one")));
}

#[test]
fn the_docs_example_is_basic_without_a_chip() {
    let pc = pc(FakeKeeper::weak());
    assert_eq!(pc.save(TOKEN, b"one"), Ok(()));
    assert_eq!(pc.entry(TOKEN), Some(Entry::basic(b"one")));
    assert_eq!(pc.load(TOKEN), Ok(Some(b"one".to_vec())));
}

#[test]
fn a_failing_chip_is_not_no_chip() {
    let mut keeper = FakeKeeper::with_chip();
    keeper.hardware = Err(ErrorCode::Unavailable);
    let pc = pc(keeper);
    let failed = Err(SecureStoreError::Unavailable);
    assert_eq!(pc.save(TOKEN, b"one"), failed);
    assert_eq!(pc.entry(TOKEN), None);
}

#[test]
fn two_threads_lose_no_newer_token() {
    // One thread moves the old token, held between its read and its put, while the other one saves.
    let (at_put_to, at_put) = std::sync::mpsc::channel();
    let (go, go_from) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(Some((at_put_to, go_from)));
    let keeper = FakeKeeper::with_chip()
        .holding(TOKEN, Entry::basic(b"old"))
        .when("put", move || {
            let first = gate.lock().expect("no panic holds it").take();
            if let Some((at_put_to, go_from)) = first {
                let _ = at_put_to.send(());
                let _ = go_from.recv_timeout(super::HANG_GUARD);
            }
            Ok(())
        });
    let pc = pc(keeper);
    let stores = pc.stores.clone();
    let loads = super::on_worker(&pc.stores.basic, move |_| {
        load(&stores, TOKEN, &CancelToken::new()).map(drop)
    });
    super::next(&at_put, "the move puts");
    assert!(pc.stores.turn.try_lock().is_err(), "the move has the turn");
    let stores = pc.stores.clone();
    let saves = super::on_worker(&pc.stores.basic, move |_| {
        save(&stores, TOKEN, b"newer", &CancelToken::new())
    });
    go.send(()).expect("the move waits");
    assert_eq!(super::next(&loads, "the load ends"), Ok(()));
    assert_eq!(super::next(&saves, "the save ends"), Ok(()));
    assert_eq!(pc.entry(TOKEN), Some(Entry::in_hardware(b"newer")));
}

#[test]
fn a_planted_key_is_not_used() {
    const OWN: &[u8] = &[7; 32];
    let opens = |key: &[u8; 32]| key == OWN;
    for (kept, has_data, answer) in [
        (None, false, None),
        (None, true, Some(false)),
        (Some(OWN), true, Some(true)),
        (Some(&[9; 32][..]), true, Some(false)),
        (Some(&OWN[1..]), true, Some(false)),
        // At a first start there is nothing to check it against.
        (Some(&[9; 32][..]), false, None),
    ] {
        let mut keeper = FakeKeeper::with_chip();
        if let Some(kept) = kept {
            keeper = keeper.holding("data-key", Entry::basic(kept));
        }
        let pc = pc(keeper);
        let got = wait_for(&pc.stores.basic, move |store| {
            key_example::ask(store, has_data.then_some(&opens as _))
        });
        assert_eq!(got, answer, "{kept:?}");
    }
}
