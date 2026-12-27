//! No block is freed that still holds a secret, on the host's thread or on the engine's, in every
//! way that a call ends.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, PluginError, Zeroizing};
use framebind_test::free_spy::watch;

use super::{
    ANY, APP_ONLY, Call, EndedThread, HARDWARE, KEEPER_GUARD, MARKER, NAME, get, next, put,
};
use crate::platform::testing::Bench;
use crate::platform::{
    ErrorCode, FoundSecret, Hardware, Kept, KeptIn, SecretKeeper, SecureStoreEngine, Strength,
    UnlockCancel,
};
use crate::secret::Secret;
use crate::security::{KeyHolder, Readers};

/// What the keeper does with a put and a get, once it has the secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Answer,
    Fail,
    Panic,
    /// Leaves a copy unwiped, so the spy has something to see.
    Leak,
    /// Waits for the test's word first.
    Hang,
    /// Sets the flag of the call's cancel as it answers.
    CancelLate,
}

/// A keeper that holds the marker and makes no copy but the one it hands out.
pub(super) struct MarkerKeeper {
    does: Does,
    /// A put gave it the secret, or a get handed one out.
    had_secret: Arc<AtomicBool>,
    runs: Mutex<Sender<()>>,
    go: Mutex<Receiver<()>>,
    flag: Arc<AtomicBool>,
}

impl MarkerKeeper {
    pub(super) fn answering() -> MarkerKeeper {
        MarkerKeeper::made(Does::Answer).0
    }

    /// One that says that it runs, and waits for a word, in a put and a get.
    pub(super) fn hanging() -> (MarkerKeeper, Receiver<()>, Sender<()>) {
        MarkerKeeper::made(Does::Hang)
    }

    fn made(does: Does) -> (MarkerKeeper, Receiver<()>, Sender<()>) {
        let (runs_to, runs) = mpsc::channel();
        let (go, go_from) = mpsc::channel();
        let keeper = MarkerKeeper {
            does,
            had_secret: Arc::default(),
            runs: Mutex::new(runs_to),
            go: Mutex::new(go_from),
            flag: Arc::default(),
        };
        (keeper, runs, go)
    }

    fn work(&self, secret: &Secret) -> Result<(), ErrorCode> {
        let has_secret = secret.expose().ends_with(MARKER.as_bytes());
        self.had_secret.store(has_secret, Ordering::SeqCst);
        match self.does {
            Does::Answer => {}
            Does::Fail => return Err(ErrorCode::Io),
            Does::Panic => panic!("the keeper panics"),
            Does::Leak => drop(secret.expose().to_vec()),
            Does::Hang => {
                let _ = self.runs.lock().expect("one call").send(());
                let _ = self.go.lock().expect("one call").recv_timeout(KEEPER_GUARD);
            }
            Does::CancelLate => self.flag.store(true, Ordering::SeqCst),
        }
        Ok(())
    }
}

impl SecretKeeper for MarkerKeeper {
    fn readers(&self) -> Readers {
        Readers::AnyProgramOfTheUser
    }

    fn has_hardware(&self) -> Result<Hardware, ErrorCode> {
        Ok(Hardware::Here)
    }

    fn security(&self, _: Strength) -> Result<KeyHolder, ErrorCode> {
        Ok(KeyHolder::Unknown)
    }

    fn look(&self, _: &str) -> Result<Kept, ErrorCode> {
        Ok(Kept::Nothing)
    }

    fn count(&self) -> Result<usize, ErrorCode> {
        Ok(0)
    }

    fn put(&self, _: &str, secret: &Secret, _: Strength) -> Result<(), ErrorCode> {
        self.work(secret)
    }

    /// The secret named `large` is over the cap.
    fn get(&self, name: &str, _: Strength) -> Result<Option<FoundSecret>, ErrorCode> {
        let filler = if name == "large" {
            crate::MAX_SECRET_BYTES
        } else {
            0
        };
        let mut bytes = Zeroizing::new(Vec::with_capacity(filler + MARKER.len()));
        bytes.resize(filler, b'x');
        bytes.extend_from_slice(MARKER.as_bytes());
        let secret = Secret::new(bytes);
        self.work(&secret)?;
        Ok(Some(FoundSecret::new(secret, KeptIn::Software)))
    }

    fn delete(&self, _: &str) -> Result<bool, ErrorCode> {
        Ok(true)
    }

    fn clear(&self) -> Result<(), ErrorCode> {
        Ok(())
    }

    fn unlock(&self, _: Strength, _: &UnlockCancel) -> Result<(), ErrorCode> {
        Ok(())
    }
}

struct Wipes {
    engine: SecureStoreEngine<MarkerKeeper>,
    had_secret: Arc<AtomicBool>,
    flag: Arc<AtomicBool>,
    runs: Receiver<()>,
    go: Sender<()>,
    ended: Receiver<EndedThread>,
}

fn wipes(does: Does) -> Wipes {
    let (keeper, runs, go) = MarkerKeeper::made(does);
    let (ended_to, ended) = mpsc::channel();
    let had_secret = Arc::clone(&keeper.had_secret);
    let flag = Arc::clone(&keeper.flag);
    let engine = Bench::new().engine(keeper);
    engine.shared.seam.tell(ended_to);
    Wipes {
        engine,
        had_secret,
        flag,
        runs,
        go,
        ended,
    }
}

/// How a call ended: its answer without the bytes, and the blocks freed holding the marker.
#[derive(Debug, PartialEq, Eq)]
struct Ended {
    answer: Option<Result<usize, PluginError>>,
    on_host: u32,
    on_work: u32,
    had_secret: bool,
}

impl Wipes {
    fn call(&self, (method, payload): Call) -> (HalfCall, Receiver<Result<usize, PluginError>>) {
        let (answer_to, answer) = mpsc::channel();
        let reply = HalfReply::new(
            1,
            true,
            Arc::clone(&self.flag),
            Arc::new(move |_, result| {
                // As a host does: what it was given is its to wipe.
                let _ = answer_to.send(result.map(|bytes| Zeroizing::new(bytes).len()));
            }),
        );
        (HalfCall::new(1, method, true, payload, reply), answer)
    }

    /// Makes one call that reaches the keeper's thread, and waits for the thread's end.
    fn ends(&self, request: Call) -> Ended {
        let (call, answer) = self.call(request);
        let ((), on_host) = watch(MARKER, || self.engine.call(call));
        let on_work = next(&self.ended, "the work ends").freed;
        Ended {
            answer: answer.try_recv().ok(),
            on_host,
            on_work,
            had_secret: self.had_secret.load(Ordering::SeqCst),
        }
    }

    /// Makes one call that hangs in the keeper, has `leave` end the wait for it, and lets the
    /// keeper go on only then.
    fn ends_late(
        &self,
        request: Call,
        leave: impl FnOnce(&SecureStoreEngine<MarkerKeeper>, &AtomicBool),
    ) -> Ended {
        let (call, answer) = self.call(request);
        let engine = &self.engine;
        let on_host = thread::scope(|scope| {
            let host = scope.spawn(move || watch(MARKER, || engine.call(call)).1);
            next(&self.runs, "the keeper hangs");
            leave(engine, &self.flag);
            host.join().expect("the host's thread goes on")
        });
        self.go.send(()).expect("the keeper waits");
        let on_work = next(&self.ended, "the work ends").freed;
        Ended {
            answer: answer.try_recv().ok(),
            on_host,
            on_work,
            had_secret: self.had_secret.load(Ordering::SeqCst),
        }
    }
}

fn wiped(answer: Option<Result<usize, PluginError>>) -> Ended {
    Ended {
        answer,
        on_host: 0,
        on_work: 0,
        had_secret: true,
    }
}

fn failed(code: ErrorCode) -> Option<Result<usize, PluginError>> {
    Some(Err(code.into()))
}

/// The version, the flag, the length and the secret.
const FOUND_BYTES: usize = 6 + MARKER.len();

fn marker_put(strength: Strength) -> Call {
    put(strength, NAME, MARKER.as_bytes())
}

#[test]
fn a_copy_that_is_left_is_seen() {
    for request in [marker_put(ANY), get(ANY, NAME)] {
        let ended = wipes(Does::Leak).ends(request);
        assert_eq!((ended.on_host, ended.on_work), (0, 1));
    }
}

#[test]
fn a_put_leaves_no_copy() {
    for (does, answer) in [
        (Does::Answer, Some(Ok(1))),
        (Does::Fail, failed(ErrorCode::Io)),
        (Does::Panic, failed(ErrorCode::Unavailable)),
        (Does::CancelLate, None),
    ] {
        let ended = wipes(does).ends(marker_put(ANY));
        assert_eq!(ended, wiped(answer), "{does:?}");
    }
}

#[test]
fn a_get_leaves_no_copy() {
    for (does, answer) in [
        (Does::Answer, Some(Ok(FOUND_BYTES))),
        (Does::Fail, failed(ErrorCode::Io)),
        (Does::Panic, failed(ErrorCode::Unavailable)),
        (Does::CancelLate, None),
    ] {
        let ended = wipes(does).ends(get(ANY, NAME));
        assert_eq!(ended, wiped(answer), "{does:?}");
    }
}

#[test]
fn a_refused_find_leaves_no_copy() {
    let weaker = wipes(Does::Answer).ends(get(HARDWARE, NAME));
    assert_eq!(weaker, wiped(failed(ErrorCode::TooWeak)));
    let large = wipes(Does::Answer).ends(get(ANY, "large"));
    assert_eq!(large, wiped(failed(ErrorCode::Corrupt)));
}

#[test]
fn a_late_secret_is_wiped() {
    for request in [get(ANY, NAME), marker_put(ANY)] {
        let cancelled = wipes(Does::Hang).ends_late(request.clone(), |engine, flag| {
            flag.store(true, Ordering::SeqCst);
            engine.cancel(1);
        });
        assert_eq!(cancelled, wiped(None));
        let closed = wipes(Does::Hang).ends_late(request, |engine, _| engine.close());
        assert_eq!(closed, wiped(Some(Err(PluginError::HostGone))));
    }
}

#[test]
fn a_put_that_is_refused_leaves_no_copy() {
    let too_long = |(method, mut payload): Call| {
        payload.push(0);
        (method, payload)
    };
    let with_byte = |at: usize, byte: u8| {
        let (method, mut payload) = marker_put(ANY);
        payload[at] = byte;
        (method, payload)
    };
    let cases = [
        (too_long(marker_put(ANY)), PluginError::BadMessage),
        (with_byte(0, 2), PluginError::BadMessage),
        (with_byte(1, 0x80), ErrorCode::TooWeak.into()),
        (with_byte(6, b'.'), ErrorCode::BadName.into()),
        ((9, marker_put(ANY).1), PluginError::UnknownMethod),
    ];
    for (request, refusal) in cases {
        let wipes = wipes(Does::Answer);
        let (call, answer) = wipes.call(request);
        let ((), freed) = watch(MARKER, || wipes.engine.call(call));
        assert_eq!((answer.try_recv(), freed), (Ok(Err(refusal)), 0));
    }
    // This one is judged on the keeper's thread.
    let weak = wipes(Does::Answer).ends(marker_put(APP_ONLY));
    assert_eq!(weak.answer, failed(ErrorCode::TooWeak));
    assert_eq!((weak.on_host, weak.on_work, weak.had_secret), (0, 0, false));
}

#[test]
fn a_put_with_no_thread_leaves_no_copy() {
    let wipes = wipes(Does::Answer);
    wipes.engine.shared.seam.refuse(true);
    let (call, answer) = wipes.call(marker_put(ANY));
    let ((), freed) = watch(MARKER, || wipes.engine.call(call));
    let answer = answer.try_recv().ok();
    assert_eq!((answer, freed), (failed(ErrorCode::Unavailable), 0));
}

#[test]
fn a_busy_put_leaves_no_copy() {
    let wipes = wipes(Does::Hang);
    let stuck = wipes.ends_late(get(ANY, NAME), |engine, flag| {
        flag.store(true, Ordering::SeqCst);
        engine.cancel(1);
        let (answer_to, answer) = mpsc::channel();
        let reply = HalfReply::new(
            2,
            true,
            Arc::default(),
            Arc::new(move |_, result| {
                let _ = answer_to.send(result);
            }),
        );
        let (method, payload) = marker_put(ANY);
        let call = HalfCall::new(2, method, true, payload, reply);
        let ((), freed) = watch(MARKER, || engine.call(call));
        let busy = Ok(Err(ErrorCode::Busy.into()));
        assert_eq!((answer.try_recv(), freed), (busy, 0));
    });
    assert_eq!((stuck.on_host, stuck.on_work), (0, 0));
}

#[test]
fn a_name_is_wiped() {
    const NAME_MARKER: &str = "marker-of-a-name";
    let wipes = wipes(Does::Answer);
    wipes.engine.shared.seam.watch_for(NAME_MARKER);
    for request in [
        put(ANY, NAME_MARKER, b"x"),
        get(ANY, NAME_MARKER),
        super::delete(NAME_MARKER),
    ] {
        let (call, answer) = wipes.call(request);
        let ((), on_host) = watch(NAME_MARKER, || wipes.engine.call(call));
        let on_work = next(&wipes.ended, "the work ends").freed;
        assert_eq!((on_host, on_work), (0, 0));
        assert!(answer.try_recv().expect("an answer").is_ok());
    }
    let plain = NAME_MARKER.to_owned();
    let ((), freed) = watch(NAME_MARKER, || drop(plain));
    assert_eq!(freed, 1, "the spy sees a name that is not wiped");
}
