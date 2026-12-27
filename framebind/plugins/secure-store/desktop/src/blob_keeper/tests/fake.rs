//! A Windows that a test makes: a folder of the user's, and the stand-in for the encryption, which
//! fails with the code that a test sets.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use zeroize::Zeroizing;

use super::*;
use crate::blob::stand_in::StandIn;

/// What the codes are when no call fails.
const NONE: u64 = u64::MAX;

/// What the keepers of one fake share.
struct Codes {
    sealing: AtomicU64,
    opening: AtomicU64,
    /// A decryption succeeds with a changed output, as Microsoft says that it can.
    changes: AtomicBool,
}

pub(super) struct FakeWindows {
    /// The folder of the user's local app data.
    pub(super) base: Arc<TemporaryFolder>,
    codes: Arc<Codes>,
    pub(super) bench: Bench,
}

impl FakeWindows {
    pub(super) fn new() -> FakeWindows {
        FakeWindows {
            base: Arc::new(TemporaryFolder::new()),
            codes: Arc::new(Codes {
                sealing: NONE.into(),
                opening: NONE.into(),
                changes: false.into(),
            }),
            bench: Bench::new(),
        }
    }

    /// A keeper of `app` over this Windows. Each step of its files and each call of the encryption
    /// is a step of the bench.
    pub(super) fn keeper(&self, app: &str) -> BlobKeeper {
        let app = AppId::new(app).expect("the id is good");
        let base = Arc::clone(&self.base);
        let protector = Fake {
            codes: Arc::clone(&self.codes),
            bench: self.bench.clone(),
        };
        let find_base = Box::new(move || Ok(base.to_path_buf()));
        let mut keeper = BlobKeeper::new(app, find_base, Box::new(protector));
        let bench = self.bench.clone();
        keeper.files.on_step(move |_| {
            bench.step();
            Ok(())
        });
        keeper
    }

    /// Every later encryption fails with `code`; with `None` it works.
    pub(super) fn fail_sealing(&self, code: Option<u32>) {
        let code = code.map_or(NONE, u64::from);
        self.codes.sealing.store(code, Ordering::SeqCst);
    }

    /// Every later decryption succeeds with another output.
    pub(super) fn change_opened(&self, changes: bool) {
        self.codes.changes.store(changes, Ordering::SeqCst);
    }

    /// The same for every later decryption.
    pub(super) fn fail_opening(&self, code: Option<u32>) {
        let code = code.map_or(NONE, u64::from);
        self.codes.opening.store(code, Ordering::SeqCst);
    }
}

struct Fake {
    codes: Arc<Codes>,
    bench: Bench,
}

fn check(code: &AtomicU64) -> Result<(), u32> {
    u32::try_from(code.load(Ordering::SeqCst)).map_or(Ok(()), Err)
}

impl Protector for Fake {
    fn protect(&self, plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, u32> {
        self.bench.step();
        check(&self.codes.sealing)?;
        StandIn.protect(plain, entropy)
    }

    fn unprotect(&self, sealed: &[u8], entropy: &[u8]) -> Result<Zeroizing<Vec<u8>>, u32> {
        self.bench.step();
        check(&self.codes.opening)?;
        let mut opened = StandIn.unprotect(sealed, entropy)?;
        if self.codes.changes.load(Ordering::SeqCst) {
            opened[0] ^= 1;
        }
        Ok(opened)
    }

    fn sha256(&self, bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, u32> {
        StandIn.sha256(bytes)
    }
}
