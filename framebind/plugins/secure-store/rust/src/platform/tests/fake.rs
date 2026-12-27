//! A keeper in memory. It hands out what it finds without judging the strength, so every test of
//! the strength is one of the engine's own check.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{
    Answer, Call, CallTicket, EndedThread, HalfDriver, KEEPER_GUARD, SecureStoreEngine, next,
};
use crate::platform::testing::Bench;
use crate::platform::{
    ErrorCode, FoundSecret, Hardware, Kept, KeptIn, SecretKeeper, Strength, UnlockCancel,
};
use crate::secret::Secret;
use crate::security::{KeyHolder, Readers};

/// Runs at the start of each call, with the call's name; its error is the call's.
type OnCall = Box<dyn Fn(&'static str) -> Result<(), ErrorCode> + Send + Sync>;

/// What an `unlock` does.
pub(super) type OnUnlock = Box<dyn Fn(&UnlockCancel) -> Result<(), ErrorCode> + Send + Sync>;

/// What a name holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Secret {
        bytes: Vec<u8>,
        is_in_hardware: bool,
    },
    /// Of a newer version of the app.
    Newer,
    /// Changed, and seen to be.
    Damaged,
}

impl Entry {
    pub(crate) fn basic(bytes: &[u8]) -> Entry {
        Entry::Secret {
            bytes: bytes.to_vec(),
            is_in_hardware: false,
        }
    }

    pub(crate) fn in_hardware(bytes: &[u8]) -> Entry {
        Entry::Secret {
            bytes: bytes.to_vec(),
            is_in_hardware: true,
        }
    }

    fn hangs_on_the_key(&self) -> bool {
        matches!(
            self,
            Entry::Secret {
                is_in_hardware: true,
                ..
            }
        )
    }
}

/// What a test looks at while the keeper is the engine's.
#[derive(Default)]
pub(crate) struct Store {
    pub(crate) kept: BTreeMap<String, Entry>,
    /// The calls, in order.
    pub(crate) calls: Vec<&'static str>,
    /// The strengths that `security`, `put` and `unlock` were given, in order.
    pub(crate) strengths: Vec<Strength>,
}

pub(crate) struct FakeKeeper {
    pub(crate) readers: Readers,
    pub(crate) hardware: Result<Hardware, ErrorCode>,
    /// A get says "none" whatever is there.
    pub(crate) overlooks: bool,
    pub(crate) key: KeyHolder,
    /// What hangs on the hardware's key cannot be read any more, and a put makes no new key while
    /// something hangs on the dead one.
    pub(crate) is_key_dead: Arc<AtomicBool>,
    pub(crate) on_call: OnCall,
    pub(crate) on_unlock: OnUnlock,
    pub(crate) store: Arc<Mutex<Store>>,
}

impl FakeKeeper {
    /// One that nothing is wrong with: this app alone reads it, and hardware holds its key.
    pub(crate) fn good() -> FakeKeeper {
        FakeKeeper {
            readers: Readers::ThisApp,
            hardware: Ok(Hardware::Here),
            overlooks: false,
            key: KeyHolder::SecureEnclave,
            is_key_dead: Arc::default(),
            on_call: Box::new(|_| Ok(())),
            on_unlock: Box::new(|_| Ok(())),
            store: Arc::default(),
        }
    }

    /// As on Linux: any program reads it, and no hardware.
    pub(crate) fn weak() -> FakeKeeper {
        FakeKeeper {
            readers: Readers::AnyProgramOfTheUser,
            hardware: Ok(Hardware::CertainlyNone),
            key: KeyHolder::Unknown,
            ..FakeKeeper::good()
        }
    }

    /// As on Windows with a security chip.
    pub(crate) fn with_chip() -> FakeKeeper {
        FakeKeeper {
            readers: Readers::AnyProgramOfTheUser,
            key: KeyHolder::Tpm,
            ..FakeKeeper::good()
        }
    }

    /// One whose `call` does `what`.
    pub(crate) fn when(
        self,
        call: &'static str,
        what: impl Fn() -> Result<(), ErrorCode> + Send + Sync + 'static,
    ) -> FakeKeeper {
        FakeKeeper {
            on_call: Box::new(move |name| if name == call { what() } else { Ok(()) }),
            ..self
        }
    }

    /// One whose `call` says on the first channel that it runs, and waits for a word on the second,
    /// each time.
    pub(crate) fn blocking(self, call: &'static str) -> (FakeKeeper, Receiver<()>, Sender<()>) {
        let (runs_to, runs) = mpsc::channel();
        let (go, go_from) = mpsc::channel::<()>();
        let gate = Mutex::new((runs_to, go_from));
        let keeper = self.when(call, move || {
            let gate = gate.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = gate.0.send(());
            // Ends with the test too, whose sender then drops.
            let _ = gate.1.recv_timeout(KEEPER_GUARD);
            Ok(())
        });
        (keeper, runs, go)
    }

    pub(crate) fn holding(self, name: &str, entry: Entry) -> FakeKeeper {
        lock(&self.store).kept.insert(name.to_owned(), entry);
        self
    }

    /// Notes the call, then does what the test wants of it, with no lock held.
    fn begin(&self, call: &'static str) -> Result<(), ErrorCode> {
        lock(&self.store).calls.push(call);
        (self.on_call)(call)
    }

    fn is_dead(&self) -> bool {
        self.is_key_dead.load(Ordering::SeqCst)
    }
}

impl SecretKeeper for FakeKeeper {
    fn readers(&self) -> Readers {
        self.readers
    }

    fn has_hardware(&self) -> Result<Hardware, ErrorCode> {
        self.begin("has_hardware")?;
        self.hardware
    }

    fn security(&self, strength: Strength) -> Result<KeyHolder, ErrorCode> {
        self.begin("security")?;
        lock(&self.store).strengths.push(strength);
        Ok(self.key)
    }

    fn look(&self, name: &str) -> Result<Kept, ErrorCode> {
        self.begin("look")?;
        Ok(match lock(&self.store).kept.get(name) {
            None => Kept::Nothing,
            Some(Entry::Secret { .. } | Entry::Damaged) => Kept::Secret,
            Some(Entry::Newer) => Kept::UnknownVersion,
        })
    }

    fn count(&self) -> Result<usize, ErrorCode> {
        self.begin("count")?;
        Ok(lock(&self.store).kept.len())
    }

    fn put(&self, name: &str, secret: &Secret, strength: Strength) -> Result<(), ErrorCode> {
        self.begin("put")?;
        let mut store = lock(&self.store);
        store.strengths.push(strength);
        if strength.needs_hardware() && self.is_dead() {
            if store.kept.values().any(Entry::hangs_on_the_key) {
                return Err(ErrorCode::KeyLost);
            }
            self.is_key_dead.store(false, Ordering::SeqCst);
        }
        let entry = Entry::Secret {
            bytes: secret.expose().to_vec(),
            is_in_hardware: strength.needs_hardware(),
        };
        store.kept.insert(name.to_owned(), entry);
        Ok(())
    }

    fn get(&self, name: &str, _: Strength) -> Result<Option<FoundSecret>, ErrorCode> {
        self.begin("get")?;
        match lock(&self.store).kept.get(name) {
            None => Ok(None),
            Some(_) if self.overlooks => Ok(None),
            Some(Entry::Newer) => Err(ErrorCode::UnknownVersion),
            Some(Entry::Damaged) => Err(ErrorCode::Corrupt),
            Some(entry) if entry.hangs_on_the_key() && self.is_dead() => Err(ErrorCode::KeyLost),
            Some(Entry::Secret {
                bytes,
                is_in_hardware,
            }) => {
                let secret = Secret::new(bytes.clone().into());
                let kept_in = if *is_in_hardware {
                    KeptIn::Hardware
                } else {
                    KeptIn::Software
                };
                Ok(Some(FoundSecret::new(secret, kept_in)))
            }
        }
    }

    fn delete(&self, name: &str) -> Result<bool, ErrorCode> {
        self.begin("delete")?;
        Ok(lock(&self.store).kept.remove(name).is_some())
    }

    fn clear(&self) -> Result<(), ErrorCode> {
        self.begin("clear")?;
        lock(&self.store).kept.clear();
        Ok(())
    }

    fn unlock(&self, strength: Strength, cancel: &UnlockCancel) -> Result<(), ErrorCode> {
        self.begin("unlock")?;
        lock(&self.store).strengths.push(strength);
        (self.on_unlock)(cancel)
    }
}

/// An engine over a fake keeper, run by the driver.
pub(crate) struct Rig {
    pub(crate) driver: HalfDriver,
    pub(crate) engine: Arc<SecureStoreEngine<FakeKeeper>>,
    pub(crate) store: Arc<Mutex<Store>>,
    pub(super) ended: Receiver<EndedThread>,
}

/// Its engine takes no turn with another test's.
pub(crate) fn rig(keeper: FakeKeeper) -> Rig {
    rig_at(&Bench::new(), keeper)
}

/// Beside every other rig at `bench`.
pub(super) fn rig_at(bench: &Bench, keeper: FakeKeeper) -> Rig {
    let store = Arc::clone(&keeper.store);
    let engine = Arc::new(bench.engine(keeper));
    let (ended_to, ended) = mpsc::channel();
    engine.shared.seam.tell(ended_to);
    let half = Arc::clone(&engine);
    Rig {
        driver: HalfDriver::new(half),
        engine,
        store,
        ended,
    }
}

impl Rig {
    pub(super) fn send(&self, (method, payload): Call) -> CallTicket {
        self.driver.call(method, payload)
    }

    /// The call's answer.
    pub(super) fn ask(&self, call: Call) -> Answer {
        self.send(call).answer()
    }

    /// The keeper's calls since the last take.
    pub(super) fn calls(&self) -> Vec<&'static str> {
        std::mem::take(&mut lock(&self.store).calls)
    }

    pub(super) fn entry(&self, name: &str) -> Option<Entry> {
        lock(&self.store).kept.get(name).cloned()
    }

    /// Waits for the end of the next thread, and checks its name.
    pub(super) fn thread_ends(&self, name: &str) -> u32 {
        let ended = next(&self.ended, "a thread of the engine ends");
        assert_eq!(ended.name, name);
        ended.freed
    }
}

pub(crate) fn lock(store: &Mutex<Store>) -> MutexGuard<'_, Store> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}
