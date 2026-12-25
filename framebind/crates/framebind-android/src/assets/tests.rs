//! The read's steps against a scripted platform: which calls are made, in which order, what
//! each refusal answers, and how the host's owner waits for reads before it lets go.

use std::ffi::CStr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use framebind_core::image::{AssetPath, AssetReader, ImageError, MAX_ASSET_PATH_BYTES};
use framebind_core::plugin::CancelToken;

use super::plan::{ASSET_READ_CHUNK_BYTES, SetAssetsRefusal, check_set_assets};
use super::{AssetCalls, Owner, Reference};

/// One call the read made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    Open,
    Length,
    Read(usize),
    Close,
}

/// What happened, in order, across the read and the owner's release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Closed,
    Released { read_inside: bool },
}

/// How long a latch waits before the test fails: a hang guard only, never a timing.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// A one-way gate a thread waits on until another opens it.
#[derive(Default)]
struct Latch {
    open: Mutex<bool>,
    opened: Condvar,
}

impl Latch {
    fn open(&self) {
        *self.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.opened.notify_all();
    }

    /// Waits until it is open; past [`HANG_GUARD`] the test fails rather than hangs.
    fn wait(&self) {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let (open, waited) = self
            .opened
            .wait_timeout_while(open, HANG_GUARD, |open| !*open)
            .unwrap_or_else(PoisonError::into_inner);
        assert!(
            *open && !waited.timed_out(),
            "hang guard: the latch never opened"
        );
    }
}

/// Holds a read inside the platform's `read` until the test lets it go.
#[derive(Default)]
struct Hold {
    entered: Latch,
    go: Latch,
}

/// A platform that answers what the test set, and records every call.
struct Script {
    found: bool,
    length: i64,
    /// The asset's bytes, which reads hand out in order.
    bytes: Vec<u8>,
    /// The most bytes one read answers with; `None` answers all that was asked.
    step: Option<usize>,
    /// Answers every read with this in place of the bytes.
    read_answer: Option<i32>,
    cancel_during: Option<Call>,
    panic_in_read: bool,
    hold: Option<Arc<Hold>>,
    cancel: CancelToken,
    position: Mutex<usize>,
    calls: Mutex<Vec<Call>>,
    names: Mutex<Vec<Vec<u8>>>,
    events: Arc<Mutex<Vec<Event>>>,
    inside: Arc<AtomicBool>,
}

impl Script {
    /// An asset holding `bytes`, which every call reads.
    fn new(bytes: Vec<u8>) -> Script {
        Script {
            found: true,
            length: i64::try_from(bytes.len()).expect("a test asset fits an i64"),
            bytes,
            step: None,
            read_answer: None,
            cancel_during: None,
            panic_in_read: false,
            hold: None,
            cancel: CancelToken::new(),
            position: Mutex::new(0),
            calls: Mutex::new(Vec::new()),
            names: Mutex::new(Vec::new()),
            events: Arc::new(Mutex::new(Vec::new())),
            inside: Arc::new(AtomicBool::new(false)),
        }
    }

    fn record(&self, call: Call) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
        if self.cancel_during == Some(call) {
            self.cancel.cancel();
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl AssetCalls for Script {
    type Asset = ();

    fn open(&self, name: &CStr) -> Option<()> {
        self.record(Call::Open);
        self.names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(name.to_bytes_with_nul().to_vec());
        self.inside.store(self.found, Ordering::SeqCst);
        self.found.then_some(())
    }

    fn length(&self, (): &()) -> i64 {
        self.record(Call::Length);
        self.length
    }

    fn read(&self, (): &mut (), into: &mut [u8]) -> i32 {
        self.record(Call::Read(into.len()));
        if let Some(hold) = &self.hold {
            hold.entered.open();
            hold.go.wait();
        }
        assert!(!self.panic_in_read, "the platform's read panicked");
        if let Some(answer) = self.read_answer {
            return answer;
        }
        let mut position = self.position.lock().unwrap_or_else(PoisonError::into_inner);
        let left = &self.bytes[*position..];
        let n = into
            .len()
            .min(left.len())
            .min(self.step.unwrap_or(usize::MAX));
        into[..n].copy_from_slice(&left[..n]);
        *position += n;
        i32::try_from(n).expect("a read step fits an i32")
    }

    fn close(&self, (): ()) {
        self.record(Call::Close);
        self.inside.store(false, Ordering::SeqCst);
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Event::Closed);
    }
}

/// Records its release, and whether a read was inside the platform's calls then.
struct Recorded {
    events: Arc<Mutex<Vec<Event>>>,
    inside: Arc<AtomicBool>,
}

impl Reference for Recorded {
    fn release(self) {
        let read_inside = self.inside.load(Ordering::SeqCst);
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Event::Released { read_inside });
    }
}

/// The owner of a reader over `script`, and the script's event log.
fn owner(script: Script) -> (Owner<Script, Recorded>, Arc<Mutex<Vec<Event>>>) {
    let events = Arc::clone(&script.events);
    let reference = Recorded {
        events: Arc::clone(&events),
        inside: Arc::clone(&script.inside),
    };
    (Owner::new(script, reference), events)
}

fn path(text: &str) -> AssetPath {
    AssetPath::new(text).expect("a valid test path")
}

/// A read of `script` with cap `max`, and the calls it made.
fn read(script: Script, max: usize) -> (Result<Vec<u8>, ImageError>, Vec<Call>) {
    let cancel = script.cancel.clone();
    let (owner, _) = owner(script);
    let reader = owner.reader();
    let result = reader.read(&path("images/a.png"), max, &cancel);
    let calls = reader.calls.calls();
    (result.map(|bytes| bytes.to_vec()), calls)
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

#[test]
fn an_asset_is_read_whole_and_closed() {
    let bytes = pattern(100);
    let (result, calls) = read(Script::new(bytes.clone()), 1_000);
    assert_eq!(result, Ok(bytes));
    assert_eq!(
        calls,
        [Call::Open, Call::Length, Call::Read(100), Call::Close]
    );
}

#[test]
fn a_length_past_the_cap_is_refused_before_reading() {
    let (result, calls) = read(Script::new(pattern(101)), 100);
    assert_eq!(result, Err(ImageError::TooLarge));
    assert_eq!(calls, [Call::Open, Call::Length, Call::Close], "no read");
}

#[test]
fn a_length_at_the_cap_is_read() {
    let bytes = pattern(100);
    let (result, _) = read(Script::new(bytes.clone()), 100);
    assert_eq!(result, Ok(bytes));
}

#[test]
fn a_missing_asset_is_not_found() {
    let mut script = Script::new(Vec::new());
    script.found = false;
    let (result, calls) = read(script, 100);
    assert_eq!(result, Err(ImageError::NotFound));
    assert_eq!(calls, [Call::Open], "nothing to read or close");
}

#[test]
fn a_negative_length_is_an_io_error() {
    let mut script = Script::new(pattern(10));
    script.length = -1;
    let (result, calls) = read(script, 100);
    assert_eq!(result, Err(ImageError::Io));
    assert_eq!(calls, [Call::Open, Call::Length, Call::Close]);
}

/// The reader hands an empty asset on as no bytes, as `framebind_test`'s `FakeAssets` does; the
/// decoder refuses empty bytes `Malformed` (`image_decoder`'s `with_decoder`).
#[test]
fn an_empty_asset_reads_no_bytes() {
    let (result, calls) = read(Script::new(Vec::new()), 100);
    assert_eq!(result, Ok(Vec::new()));
    assert_eq!(calls, [Call::Open, Call::Length, Call::Close]);
}

#[test]
fn a_large_asset_is_read_in_chunks() {
    let bytes = pattern(2 * ASSET_READ_CHUNK_BYTES + 5);
    let (result, calls) = read(Script::new(bytes.clone()), bytes.len());
    assert_eq!(result, Ok(bytes));
    let chunk = ASSET_READ_CHUNK_BYTES;
    assert_eq!(
        calls[2..],
        [
            Call::Read(chunk),
            Call::Read(chunk),
            Call::Read(5),
            Call::Close
        ]
    );
}

#[test]
fn a_short_read_is_continued() {
    let bytes = pattern(10);
    let mut script = Script::new(bytes.clone());
    script.step = Some(4);
    let (result, calls) = read(script, 100);
    assert_eq!(result, Ok(bytes));
    assert_eq!(
        calls[2..],
        [Call::Read(10), Call::Read(6), Call::Read(2), Call::Close]
    );
}

#[test]
fn a_read_past_what_was_asked_is_refused() {
    let mut script = Script::new(pattern(10));
    script.read_answer = Some(11);
    let (result, calls) = read(script, 100);
    assert_eq!(result, Err(ImageError::Io));
    assert_eq!(calls.last(), Some(&Call::Close));
}

#[test]
fn an_early_end_is_an_io_error() {
    let mut script = Script::new(pattern(10));
    script.read_answer = Some(0);
    let (result, calls) = read(script, 100);
    assert_eq!(result, Err(ImageError::Io));
    assert_eq!(
        calls,
        [Call::Open, Call::Length, Call::Read(10), Call::Close]
    );
}

#[test]
fn a_failed_read_is_an_io_error() {
    let mut script = Script::new(pattern(10));
    script.read_answer = Some(-1);
    let (result, _) = read(script, 100);
    assert_eq!(result, Err(ImageError::Io));
}

#[test]
fn a_cancel_before_the_read_opens_nothing() {
    let script = Script::new(pattern(10));
    script.cancel.cancel();
    let (result, calls) = read(script, 100);
    assert_eq!(result, Err(ImageError::Cancelled));
    assert!(calls.is_empty(), "{calls:?}");
}

#[test]
fn a_cancel_between_chunks_closes_and_refuses() {
    let mut script = Script::new(pattern(2 * ASSET_READ_CHUNK_BYTES));
    script.cancel_during = Some(Call::Read(ASSET_READ_CHUNK_BYTES));
    let (result, calls) = read(script, usize::MAX);
    assert_eq!(result, Err(ImageError::Cancelled));
    let chunk = ASSET_READ_CHUNK_BYTES;
    assert_eq!(
        calls[2..],
        [Call::Read(chunk), Call::Close],
        "one chunk, then the close"
    );
}

#[test]
fn the_platform_gets_the_path_and_a_nul() {
    let script = Script::new(pattern(3));
    let cancel = script.cancel.clone();
    let (owner, _) = owner(script);
    let reader = owner.reader();
    reader
        .read(&path("images/photo.jpg"), 100, &cancel)
        .expect("read");
    let names = reader
        .calls
        .names
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*names, [b"images/photo.jpg\0".to_vec()]);
}

/// The reader takes only an `AssetPath`, and none can name a file outside the asset folder.
#[test]
fn a_path_outside_the_root_cannot_be_made() {
    for outside in [
        "../a.png",
        "/a.png",
        "a/../b.png",
        "\\a.png",
        "a\\..\\b.png",
        "./a.png",
    ] {
        assert_eq!(
            AssetPath::new(outside),
            Err(ImageError::Malformed),
            "{outside}"
        );
    }
    let long = "a".repeat(MAX_ASSET_PATH_BYTES + 1);
    assert_eq!(AssetPath::new(&long), Err(ImageError::TooLarge));
}

#[test]
fn a_panicking_read_closes_and_leaves_the_gate() {
    let mut script = Script::new(pattern(10));
    script.panic_in_read = true;
    let cancel = script.cancel.clone();
    let (owner, _) = owner(script);
    let reader = owner.reader();
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        reader.read(&path("a.png"), 100, &cancel)
    }));
    assert!(unwound.is_err());
    assert_eq!(reader.calls.calls().last(), Some(&Call::Close));
    let inside = reader.gate().inside();
    if inside != 0 {
        // Its drop would wait for a read that never leaves, and the test would hang, not fail.
        std::mem::forget(owner);
    }
    assert_eq!(inside, 0, "the read left the gate");
}

/// A job keeps its clone of the reader after the host dropped its owner; its read touches
/// nothing of the platform.
#[test]
fn a_read_after_the_close_is_refused() {
    let script = Script::new(pattern(10));
    let cancel = script.cancel.clone();
    let (owner, events) = owner(script);
    let reader = owner.reader();
    drop(owner);
    let result = reader.read(&path("a.png"), 100, &cancel);
    assert_eq!(result.err(), Some(ImageError::Unavailable));
    assert!(reader.calls.calls().is_empty());
    let events = events.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*events, [Event::Released { read_inside: false }]);
}

#[test]
fn destroy_waits_for_reads_before_the_reference_goes() {
    let hold = Arc::new(Hold::default());
    let mut script = Script::new(pattern(10));
    script.hold = Some(Arc::clone(&hold));
    let cancel = script.cancel.clone();
    let (owner, events) = owner(script);
    let reader = owner.reader();
    let reading = {
        let reader = owner.reader();
        thread::spawn(move || reader.read(&path("a.png"), 100, &cancel).map(|b| b.len()))
    };
    hold.entered.wait();
    let destroying = thread::spawn(move || drop(owner));
    let released = || {
        let events = events.lock().unwrap_or_else(PoisonError::into_inner);
        events
            .iter()
            .any(|event| matches!(event, Event::Released { .. }))
    };
    // The destroyer either parks on the gate (it waits) or releases (it did not wait).
    let guard = Instant::now();
    while !reader.gate().is_parked() && !released() {
        assert!(
            guard.elapsed() < HANG_GUARD,
            "hang guard: the destroyer did neither"
        );
        thread::yield_now();
    }
    assert!(!released(), "released while a read was inside");
    hold.go.open();
    assert_eq!(reading.join().expect("reader thread"), Ok(10));
    destroying.join().expect("destroying thread");
    let events = events.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(
        *events,
        [Event::Closed, Event::Released { read_inside: false }]
    );
}

#[test]
fn a_dead_handle_is_refused() {
    let asked = AtomicBool::new(false);
    let checked = check_set_assets(None, false, || {
        asked.store(true, Ordering::SeqCst);
        true
    });
    assert_eq!(checked, Err(SetAssetsRefusal::DeadHost));
    assert!(!asked.load(Ordering::SeqCst), "the JVM is not asked");
}

/// JNI's `IsInstanceOf` answers true for null, so the probe here does too.
#[test]
fn set_assets_refuses_a_null_object() {
    let checked = check_set_assets(Some(false), true, || true);
    assert_eq!(checked, Err(SetAssetsRefusal::NullObject));
}

#[test]
fn set_assets_refuses_a_wrong_object() {
    let checked = check_set_assets(Some(false), false, || false);
    assert_eq!(checked, Err(SetAssetsRefusal::WrongObject));
}

#[test]
fn set_assets_refuses_a_second_call() {
    let asked = AtomicBool::new(false);
    let checked = check_set_assets(Some(true), false, || {
        asked.store(true, Ordering::SeqCst);
        true
    });
    assert_eq!(checked, Err(SetAssetsRefusal::AlreadySet));
    assert!(!asked.load(Ordering::SeqCst), "the JVM is not asked");
}

#[test]
fn set_assets_takes_an_asset_manager_once() {
    assert_eq!(check_set_assets(Some(false), false, || true), Ok(()));
}

#[test]
fn each_refusal_logs_its_own_fixed_line() {
    let refusals = [
        SetAssetsRefusal::DeadHost,
        SetAssetsRefusal::NullObject,
        SetAssetsRefusal::WrongObject,
        SetAssetsRefusal::AlreadySet,
        SetAssetsRefusal::NoReference,
        SetAssetsRefusal::NoManager,
    ];
    let lines: Vec<&str> = refusals.iter().map(|r| r.log_line()).collect();
    assert_eq!(
        lines,
        [
            "asset_error=DeadHost",
            "asset_error=NullObject",
            "asset_error=WrongObject",
            "asset_error=AlreadySet",
            "asset_error=NoReference",
            "asset_error=NoManager",
        ]
    );
}

/// The JNI export and Kotlin's declaration are checked by name, as the keyboard's pair is.
const ASSETS_EXPORT: &str = include_str!("../jni_exports/assets.rs");
const BRIDGE_KOTLIN: &str =
    include_str!("../../../../android/host/src/main/java/dev/framebind/host/RustBridge.kt");

#[test]
fn the_bridge_declares_the_assets_export() {
    let export = "pub extern \"system\" fn Java_dev_framebind_host_RustBridge_nativeSetAssets<";
    assert_eq!(ASSETS_EXPORT.matches(export).count(), 1, "one export");
    let declared = "@JvmStatic external fun nativeSetAssets(handle: Long, assets: AssetManager)";
    assert_eq!(BRIDGE_KOTLIN.matches(declared).count(), 1, "{declared}");
}
