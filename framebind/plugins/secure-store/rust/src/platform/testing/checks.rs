//! The checks themselves. Each makes its calls as a host does: on a thread of its own, with the
//! call's flag set before the half's `cancel`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Instant;

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, PluginError};

use super::bench::HANG_GUARD;
use super::{Bench, FakeSystem, Planted};
use crate::platform::reply;
use crate::platform::{CLEAR, DELETE, ErrorCode, GET, PUT, SECURITY, Strength};
use crate::secret::Secret;
use crate::wire::{Switches, request as write};

/// What a call is answered with.
type Answer = Result<Vec<u8>, PluginError>;

/// The method and the payload of a call.
type Call = (u32, Vec<u8>);

/// A call that a check makes again at each step, with its name for a failure.
type Named = (&'static str, fn() -> Call);

const NAME: &str = "checked-name";
const OLD: &[u8] = b"the old secret";
const NEW: &[u8] = b"the new secret";
const ANY: Strength = Strength::any_strength();
const HARDWARE: Strength = Strength::any_strength().in_hardware();

/// The most steps one call of a keeper may make.
const MAX_STEPS: usize = 256;

/// Runs every check of a half over its fake system.
///
/// For the tests of a half, [outside the version promise](framebind_core#what-is-promised).
///
/// # Panics
///
/// When a check fails, with the check and what it found; and after a hang guard of 10 s.
pub fn check_half<S: FakeSystem>() {
    for planted in Planted::ALL {
        check_what_is_read::<S>(planted);
        check_what_is_deleted::<S>(planted);
    }
    check_nothing_is_none::<S>();
    let calls: [Named; 6] = [
        ("a put of a new name", || put("another-name", NEW)),
        ("a put of an old name", || put(NAME, NEW)),
        ("a get", || get(ANY, NAME)),
        ("a delete", || delete(NAME)),
        ("a clear", || (CLEAR, write::clear().finish())),
        ("a security", || {
            (SECURITY, write::security(Switches::of(ANY)).finish())
        }),
    ];
    for (what, call) in calls {
        check_a_cancel_at_each_step::<S>(what, call);
    }
    check_two_halves::<S>();
}

/// A secret that is there is read or is an error, never "none", and an error deletes nothing.
fn check_what_is_read<S: FakeSystem>(planted: Planted) {
    let system = S::new();
    if !system.plant(NAME, OLD, planted) {
        return;
    }
    let half = Arc::new(system.half());
    let found = found(OLD);
    let refused = |code: ErrorCode| Err(code.into());
    let any = ask(&half, get(ANY, NAME));
    let expected = match planted {
        Planted::InSoftware | Planted::InHardware => found.clone(),
        Planted::Damaged => refused(ErrorCode::Corrupt),
        Planted::WithoutItsKey => refused(ErrorCode::KeyLost),
        Planted::OfAnUnknownVersion => refused(ErrorCode::UnknownVersion),
    };
    assert!(any == expected, "a get of {planted:?} is not as expected");
    let hardware = ask(&half, get(HARDWARE, NAME));
    let weaker = [ErrorCode::TooWeak, ErrorCode::NoHardware].map(refused);
    match planted {
        Planted::InSoftware => assert!(
            weaker.contains(&hardware),
            "a store with hardware reads a secret that is kept in software"
        ),
        Planted::InHardware => assert!(
            hardware == found,
            "a store with hardware does not read its own secret"
        ),
        _ => assert!(hardware.is_err(), "a get of {planted:?} is no error"),
    }
    if planted == Planted::OfAnUnknownVersion {
        assert!(
            ask(&half, put(NAME, NEW)) == refused(ErrorCode::UnknownVersion),
            "a put replaces a secret of an unknown version"
        );
    }
    assert!(system.holds(NAME), "{planted:?}: an error deleted it");
}

/// `delete` and `clear` remove a secret in whatever state it is.
fn check_what_is_deleted<S: FakeSystem>(planted: Planted) {
    let system = S::new();
    if !system.plant(NAME, OLD, planted) {
        return;
    }
    let half = Arc::new(system.half());
    for was_there in [true, false] {
        assert!(
            ask(&half, delete(NAME)) == Ok(reply::deleted(was_there).into_vec()),
            "a delete of {planted:?} does not say whether it was there"
        );
        assert!(!system.holds(NAME), "a delete leaves {planted:?}");
    }
    system.plant(NAME, OLD, planted);
    system.plant("another-name", OLD, planted);
    let cleared = ask(&half, (CLEAR, write::clear().finish()));
    assert!(cleared == Ok(reply::empty().into_vec()), "a clear fails");
    for name in [NAME, "another-name"] {
        assert!(!system.holds(name), "a clear leaves {planted:?}");
    }
}

fn check_nothing_is_none<S: FakeSystem>() {
    // Kept until the answer: a system can end with its fake, as a program on a bus does.
    let system = S::new();
    let half = Arc::new(system.half());
    let nothing = ask(&half, get(ANY, NAME));
    assert!(nothing == none(), "a get in an empty system is not none");
}

/// Holds the call at its first step, its second and so on, cancels it there, and looks that the
/// half lets go at once, is `Busy` until the step went on, and holds the old secret or the new one
/// then.
fn check_a_cancel_at_each_step<S: FakeSystem>(what: &str, call: fn() -> Call) {
    for step in 0..MAX_STEPS {
        let system = S::new();
        let half = Arc::new(system.half());
        let kept = ask(&half, put(NAME, OLD));
        assert!(kept == Ok(reply::empty().into_vec()), "a put fails");
        let bench = system.bench();
        bench.hold(step);
        let made = Made::on_a_thread(&half, bench, call());
        if !bench.wait_until_held() {
            assert!(step > 0, "{what} makes no step: does the fake call `step`?");
            return;
        }
        made.cancelled.store(true, Ordering::SeqCst);
        half.cancel(Made::ID);
        let returns = bench.returns();
        let after = if returns {
            Some(ask(&half, get(ANY, NAME)))
        } else {
            None
        };
        bench.let_go();
        assert!(returns, "{what}, step {step}: `cancel` ends no wait");
        assert!(
            after == Some(Err(ErrorCode::Busy.into())),
            "{what}, step {step}: a call beside it is not Busy"
        );
        let left = ask_until_free(&half, || get(ANY, NAME));
        let holds = |secret: &[u8]| found(secret) == left;
        let is_whole = match call().0 {
            PUT => holds(OLD) || holds(NEW),
            DELETE | CLEAR => holds(OLD) || left == none(),
            _ => holds(OLD),
        };
        assert!(is_whole, "{what}, step {step}: neither the old nor the new");
        assert!(
            made.answer.try_recv().is_err(),
            "{what}, step {step}: a cancelled call is answered"
        );
    }
    panic!("{what} makes more than {MAX_STEPS} steps");
}

/// The first half closes while its keeper works. The second one stays out of the system until that
/// ended.
fn check_two_halves<S: FakeSystem>() {
    let system = S::new();
    let (first, second) = (Arc::new(system.half()), Arc::new(system.half()));
    let kept = ask(&first, put(NAME, OLD));
    assert!(kept == Ok(reply::empty().into_vec()), "a put fails");
    let bench = system.bench();
    bench.hold(0);
    let _made = Made::on_a_thread(&first, bench, put(NAME, NEW));
    assert!(bench.wait_until_held(), "a put makes no step");
    first.close();
    let returns = bench.returns();
    let beside = returns.then(|| ask(&second, get(ANY, NAME)));
    let steps = bench.count();
    bench.let_go();
    assert!(returns, "`close` ends no wait");
    assert!(
        beside == Some(Err(ErrorCode::Busy.into())) && steps == 1,
        "a second half works beside a call of the first"
    );
    assert!(
        ask(&first, get(ANY, NAME)) == Err(PluginError::HostGone),
        "a closed half takes a call: `close` is not passed on"
    );
    let left = ask_until_free(&second, || get(ANY, NAME));
    assert!(
        [found(OLD), found(NEW)].contains(&left),
        "the second half does not read what the first left"
    );
}

/// A call that a check holds.
struct Made {
    cancelled: Arc<AtomicBool>,
    answer: Receiver<Answer>,
}

impl Made {
    const ID: u64 = 1;

    /// Hands the half the call on a thread of its own, which tells the bench when it returned.
    fn on_a_thread(half: &Arc<impl PlatformHalf>, bench: &Bench, call: Call) -> Made {
        let cancelled = Arc::new(AtomicBool::new(false));
        let (call, answer) = half_call(Made::ID, &cancelled, call);
        let (half, bench) = (Arc::clone(half), bench.clone());
        thread::spawn(move || {
            half.call(call);
            bench.call_returned();
        });
        Made { cancelled, answer }
    }
}

fn half_call(
    id: u64,
    cancelled: &Arc<AtomicBool>,
    (method, payload): Call,
) -> (HalfCall, Receiver<Answer>) {
    let (answer_to, answer) = mpsc::channel();
    let answer_to = Mutex::new(answer_to);
    let reply = HalfReply::new(
        id,
        true,
        Arc::clone(cancelled),
        Arc::new(move |_, result| {
            let answer_to = answer_to.lock().unwrap_or_else(PoisonError::into_inner);
            // The check may have failed and gone.
            let _ = answer_to.send(result);
        }),
    );
    (HalfCall::new(id, method, true, payload, reply), answer)
}

/// The half's answer to a call that nothing holds.
fn ask(half: &Arc<impl PlatformHalf>, call: Call) -> Answer {
    let (call, answer) = half_call(2, &Arc::default(), call);
    half.call(call);
    answer
        .recv_timeout(HANG_GUARD)
        .expect("the half answers within the hang guard")
}

/// The same, made again while the half is `Busy`.
fn ask_until_free(half: &Arc<impl PlatformHalf>, call: impl Fn() -> Call) -> Answer {
    let begun = Instant::now();
    loop {
        let answer = ask(half, call());
        if answer != Err(ErrorCode::Busy.into()) {
            return answer;
        }
        assert!(begun.elapsed() < HANG_GUARD, "the half stays Busy");
        thread::yield_now();
    }
}

fn put(name: &str, secret: &[u8]) -> Call {
    let request = write::put(Switches::of(ANY), name, secret);
    (PUT, request.finish())
}

fn get(strength: Strength, name: &str) -> Call {
    let request = write::get(Switches::of(strength), name);
    (GET, request.finish())
}

fn delete(name: &str) -> Call {
    (DELETE, write::delete(name).finish())
}

fn found(secret: &[u8]) -> Answer {
    Ok(reply::found(&Secret::new(secret.to_vec().into())).into_vec())
}

fn none() -> Answer {
    Ok(reply::none().into_vec())
}
