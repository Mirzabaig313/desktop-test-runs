//! The engine over a fake picker: what each call answers, that one pick runs at a time, and what
//! a cancel and the close do.

use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use framebind_core::plugin::{
    HALF_FAILED_CODE, HalfCall, HalfReply, PlatformHalf, PluginError, Writer,
};
use framebind_test::free_spy::watch;
use framebind_test::plugin::half::HalfDriver;

use super::{HANG_GUARD, answered, call_by_hand};
use crate::platform::{
    ErrorCode, FilePickerEngine, ItemReader, PICK, PickCancel, PickReply, PickedItem, PickerSource,
    Shown,
};
use crate::tests::{closed_reply, reply_with};
use crate::{CHANNEL, MAX_MESSAGE_BYTES};

type Shows = Result<Shown, PluginError>;
type Reads = Result<PickReply, PluginError>;

/// A picker whose `show` is the test's closure.
struct FakePicker<F>(F);

impl<F> PickerSource for FakePicker<F>
where
    F: Fn(&[&str], &PickCancel) -> Shows + Send + Sync + 'static,
{
    fn show(&self, types: &[&str], cancel: &PickCancel) -> Shows {
        (self.0)(types, cancel)
    }
}

/// A picked item whose `read` is the test's closure.
struct FakeItem<F>(F);

impl<F: FnOnce(&ItemReader<'_>) -> Reads> PickedItem for FakeItem<F> {
    fn read(self: Box<Self>, reader: &ItemReader<'_>) -> Reads {
        (self.0)(reader)
    }
}

fn picked(read: impl FnOnce(&ItemReader<'_>) -> Reads + 'static) -> Shows {
    Ok(Shown::Picked(Box::new(FakeItem(read))))
}

fn engine<F>(show: F) -> Arc<FilePickerEngine<FakePicker<F>>>
where
    F: Fn(&[&str], &PickCancel) -> Shows + Send + Sync + 'static,
{
    Arc::new(FilePickerEngine::new(FakePicker(show)))
}

/// A picker that says on the first channel when it shows, then waits for the second one's word
/// to be closed, whatever its cancel says.
fn blocking_picker() -> (Arc<impl PlatformHalf>, Receiver<PickCancel>, Sender<()>) {
    let (shown_to, shown) = mpsc::channel();
    let (go, go_from) = mpsc::channel();
    let go_from = Mutex::new(go_from);
    let engine = engine(move |_, cancel| {
        let _ = shown_to.send(cancel.clone());
        let _ = go_from
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv_timeout(HANG_GUARD);
        Ok(Shown::Closed)
    });
    (engine, shown, go)
}

fn next<T>(from: &Receiver<T>, what: &str) -> T {
    from.recv_timeout(HANG_GUARD).expect(what)
}

/// A request for `types`.
fn request(types: &[&str]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1)
        .list_len(u32::try_from(types.len()).expect("a few types"));
    for file_type in types {
        w.str(file_type);
    }
    w.finish()
}

fn any_file() -> Vec<u8> {
    request(&[])
}

#[test]
fn the_engine_serves_the_plugins_channel() {
    let engine = engine(|_, _| Ok(Shown::Closed));
    assert_eq!(engine.channel().name(), CHANNEL.name());
    assert!(engine.channel().is_sensitive());
    assert_eq!(engine.channel().message_limit(), MAX_MESSAGE_BYTES);
    assert_eq!(engine.concurrency(), 2, "one more answers a second pick");
}

#[test]
fn a_closed_picker_answers_closed() {
    let (types_to, types) = mpsc::channel();
    let driver = HalfDriver::new(engine(move |types, _| {
        let types: Vec<String> = types.iter().map(|t| (*t).to_owned()).collect();
        let _ = types_to.send(types);
        Ok(Shown::Closed)
    }));
    for offered in [&["image/*", "application/pdf"][..], &[]] {
        let answer = driver.call(PICK, request(offered)).answer();
        assert_eq!(answer, Ok(closed_reply()));
        assert_eq!(next(&types, "the picker shows"), offered);
    }
}

#[test]
fn a_picked_file_is_the_reply() {
    let driver = HalfDriver::new(engine(|_, _| {
        picked(|reader| reader.read("a.PDF", Some("Application/PDF"), Some(4), &mut &b"%PDF"[..]))
    }));
    // Twice: the first pick's end frees the second's place.
    for _ in 0..2 {
        let answer = driver.call(PICK, any_file()).answer();
        assert_eq!(answer, Ok(reply_with("a.PDF", "application/pdf", b"%PDF")));
    }
}

#[test]
fn a_refused_call_shows_nothing() {
    let shows = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&shows);
    let driver = HalfDriver::new(engine(move |_, _| {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok(Shown::Closed)
    }));
    let malformed = driver.call(PICK, Vec::new()).answer();
    assert_eq!(malformed, Err(PluginError::BadMessage));
    let bad_type = driver.call(PICK, request(&["Image/png"])).answer();
    assert_eq!(bad_type, Err(answered(ErrorCode::BadType)));
    let method = driver.call(PICK + 1, any_file()).answer();
    assert_eq!(method, Err(PluginError::UnknownMethod));
    assert_eq!(shows.load(Ordering::SeqCst), 0);
}

#[test]
fn a_second_pick_is_busy() {
    let (engine, shown, go) = blocking_picker();
    let driver = HalfDriver::new(engine);
    let first = driver.call(PICK, any_file());
    next(&shown, "the first pick shows");
    // Answered while the first one's picker is up: the engine shows with no lock held.
    let second = driver.call(PICK, any_file()).answer();
    assert_eq!(second, Err(answered(ErrorCode::Busy)));
    assert_eq!(first.try_answer(), None);
    go.send(()).expect("the picker waits");
    assert_eq!(first.answer(), Ok(closed_reply()));
    assert!(shown.try_recv().is_err(), "the second was not shown");
}

#[test]
fn an_answer_finds_the_place_free() {
    // The answer of the first pick makes another, as an app that picks again at once.
    let engine = engine(|_, _| Ok(Shown::Closed));
    let (second, second_answer) = call_by_hand(2, &Arc::default());
    let second = Mutex::new(Some(second));
    let again = Arc::clone(&engine);
    let reply = HalfReply::new(
        1,
        true,
        Arc::default(),
        Arc::new(move |_, _| {
            let next = second.lock().unwrap_or_else(PoisonError::into_inner).take();
            again.call(next.expect("one answer"));
        }),
    );
    engine.call(HalfCall::new(1, PICK, true, any_file(), reply));
    let answer = next(&second_answer, "the second pick is answered");
    assert_eq!(answer, Ok(closed_reply()));
}

#[test]
fn a_failure_is_the_calls_answer() {
    let failures = [
        PluginError::Missing,
        ErrorCode::Unreadable.into(),
        ErrorCode::TooLarge.into(),
    ];
    for failure in failures {
        let shows = failure.clone();
        let cannot_show = HalfDriver::new(engine(move |_, _| Err(shows.clone())));
        let answer = cannot_show.call(PICK, any_file()).answer();
        assert_eq!(answer, Err(failure.clone()));
        let reads = failure.clone();
        let cannot_read = HalfDriver::new(engine(move |_, _| {
            let reads = reads.clone();
            picked(move |_| Err(reads))
        }));
        let answer = cannot_read.call(PICK, any_file()).answer();
        assert_eq!(answer, Err(failure));
    }
}

#[test]
fn a_panicking_source_frees_its_place() {
    let picks = AtomicUsize::new(0);
    let driver = HalfDriver::new(engine(move |_, _| {
        match picks.fetch_add(1, Ordering::SeqCst) {
            0 => panic!("a source's fault"),
            1 => picked(|_| panic!("an item's fault")),
            _ => Ok(Shown::Closed),
        }
    }));
    for _ in 0..2 {
        let answer = driver.call(PICK, any_file()).answer();
        assert!(
            matches!(answer, Err(PluginError::Plugin { code, .. }) if code == HALF_FAILED_CODE)
        );
    }
    let answer = driver.call(PICK, any_file()).answer();
    assert_eq!(answer, Ok(closed_reply()));
}

#[test]
fn a_cancel_ends_a_waiting_picker() {
    let (shown_to, shown) = mpsc::channel();
    let opened = Arc::new(AtomicBool::new(false));
    let was_opened = Arc::clone(&opened);
    let driver = HalfDriver::new(engine(move |_, cancel| {
        let (stop, stopped) = mpsc::channel();
        cancel.on_cancel(move || {
            let _ = stop.send(());
        });
        let _ = shown_to.send(());
        next(&stopped, "the cancel reaches the source");
        assert!(cancel.is_cancelled());
        // The user picked as the cancel came.
        let was_opened = Arc::clone(&was_opened);
        picked(move |_| {
            was_opened.store(true, Ordering::SeqCst);
            Err(PluginError::Missing)
        })
    }));
    let ticket = driver.call(PICK, any_file());
    next(&shown, "the picker shows");
    driver.cancel(&ticket);
    driver.wait_for_calls();
    assert_eq!(ticket.try_answer(), None);
    assert!(!opened.load(Ordering::SeqCst), "nobody waits for the file");
}

#[test]
fn a_cancel_hook_runs_with_no_lock() {
    // The hook returns only once the source's thread used its cancel and a second pick was
    // answered: each takes a lock of the engine's.
    let (in_hook_to, in_hook) = mpsc::channel();
    let (used_to, used) = mpsc::channel();
    let (shown_to, shown) = mpsc::channel();
    let hook_ends = Mutex::new(Some((in_hook_to, used)));
    let (in_show_to, in_show) = mpsc::channel();
    let in_show = Mutex::new(in_show);
    let shared = Mutex::new(used_to.clone());
    let driver = HalfDriver::new(engine(move |_, cancel| {
        let ends = hook_ends
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let (in_hook_to, used) = ends.expect("one pick shows");
        cancel.on_cancel(move || {
            let _ = in_hook_to.send(());
            for _ in 0..2 {
                next(&used, "both locks are free while the hook runs");
            }
        });
        let _ = shown_to.send(());
        let in_show = in_show.lock().unwrap_or_else(PoisonError::into_inner);
        next(&in_show, "the hook runs");
        assert!(cancel.is_cancelled());
        cancel.on_cancel(|| {});
        let _ = shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(());
        // Up until the second pick was answered, so it is `Busy`.
        next(&in_show, "the second pick is answered");
        Ok(Shown::Closed)
    }));
    let first = driver.call(PICK, any_file());
    next(&shown, "the picker shows");
    driver.cancel(&first);
    next(&in_hook, "the hook runs");
    in_show_to.send(()).expect("the picker waits");
    let second = driver.call(PICK, any_file()).answer();
    assert_eq!(second, Err(answered(ErrorCode::Busy)));
    used_to.send(()).expect("the hook waits");
    in_show_to.send(()).expect("the picker waits");
    driver.wait_for_hooks();
    driver.wait_for_calls();
}

#[test]
fn a_pick_cancelled_early_is_not_shown() {
    // The host's cancel came before the call registered its pick: only the flag says so.
    let shows = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&shows);
    let engine = engine(move |_, _| {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok(Shown::Closed)
    });
    let (cancelled, answer) = call_by_hand(1, &Arc::new(true.into()));
    engine.cancel(1);
    engine.call(cancelled);
    assert!(answer.try_recv().is_err());
    assert_eq!(shows.load(Ordering::SeqCst), 0);
    let (later, answer) = call_by_hand(2, &Arc::default());
    engine.call(later);
    assert_eq!(
        answer.try_recv(),
        Ok(Ok(closed_reply())),
        "the place is free"
    );
}

#[test]
fn a_cancelled_pick_is_code_five() {
    // The host drops a cancelled call's answer, so the hook is run here with its flag clear.
    let failures: [fn() -> Shows; 3] = [
        || Ok(Shown::Closed),
        || Err(PluginError::Missing),
        || picked(|reader| reader.read("", None, None, &mut io::empty())),
    ];
    for ends in failures {
        let (shown_to, shown) = mpsc::channel();
        let (go, go_from) = mpsc::channel::<()>();
        let go_from = Mutex::new(go_from);
        let engine = engine(move |_, _| {
            let _ = shown_to.send(());
            let go = go_from.lock().unwrap_or_else(PoisonError::into_inner);
            next(&go, "the test cancels");
            ends()
        });
        let (call, answer) = call_by_hand(7, &Arc::default());
        let runs = Arc::clone(&engine);
        let pick = std::thread::spawn(move || runs.call(call));
        next(&shown, "the picker shows");
        engine.cancel(7);
        go.send(()).expect("the picker waits");
        pick.join().expect("the call returns");
        assert_eq!(answer.try_recv(), Ok(Err(answered(ErrorCode::Cancelled))));
    }
}

/// A marker no other text of a test holds.
const MARKER: &str = "marked-picked-file";

/// A file that holds the marker and runs `at_end` in the read that finds its end.
struct Ending<F> {
    left: &'static [u8],
    at_end: F,
}

impl<F: FnMut()> Read for Ending<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left.is_empty() {
            (self.at_end)();
        }
        self.left.read(buf)
    }
}

#[test]
fn a_file_read_as_its_pick_ends_is_wiped() {
    // Each end of the pick, in the read that finds the file's end, after the read's last look at
    // the cancel, and again once the reply is finished and the item has yet to return it.
    let ends: [fn(&dyn PlatformHalf); 2] = [|half| half.cancel(7), |half| half.close()];
    for end in ends {
        for in_the_read in [true, false] {
            let itself: Arc<OnceLock<Weak<dyn PlatformHalf>>> = Arc::default();
            let reached = Arc::clone(&itself);
            let engine = engine(move |_, _| {
                let half = reached.get().and_then(Weak::upgrade).expect("set below");
                picked(move |reader| {
                    let mut file = Ending {
                        left: MARKER.as_bytes(),
                        at_end: || {
                            if in_the_read {
                                end(half.as_ref());
                            }
                        },
                    };
                    let reply = reader.read(MARKER, None, None, &mut file);
                    assert!(reply.is_ok(), "the read was past its last look");
                    if !in_the_read {
                        end(half.as_ref());
                    }
                    reply
                })
            });
            let half: Arc<dyn PlatformHalf> = engine.clone();
            assert!(itself.set(Arc::downgrade(&half)).is_ok());
            let (call, answer) = call_by_hand(7, &Arc::default());
            let ((), freed) = watch(MARKER, || engine.call(call));
            assert_eq!(freed, 0, "in the read: {in_the_read}");
            assert_eq!(answer.try_recv(), Ok(Err(answered(ErrorCode::Cancelled))));
        }
    }
}

#[test]
fn the_hosts_flag_alone_ends_a_pick() {
    // The host sets the flag first; the half's `cancel` may wait behind another half's hook.
    for while_shown in [true, false] {
        let flag = Arc::new(AtomicBool::new(false));
        let reads = Arc::new(AtomicUsize::new(0));
        let (hosts_flag, counter) = (Arc::clone(&flag), Arc::clone(&reads));
        let engine = engine(move |_, _| {
            if while_shown {
                hosts_flag.store(true, Ordering::SeqCst);
            }
            let (hosts_flag, counter) = (Arc::clone(&hosts_flag), Arc::clone(&counter));
            picked(move |reader| {
                counter.fetch_add(1, Ordering::SeqCst);
                let mut file = Ending {
                    left: b"x",
                    at_end: || {
                        counter.fetch_add(1, Ordering::SeqCst);
                    },
                };
                hosts_flag.store(true, Ordering::SeqCst);
                reader.read("", None, None, &mut file)
            })
        });
        let (call, answer) = call_by_hand(1, &flag);
        engine.call(call);
        assert!(answer.try_recv().is_err());
        let opened = usize::from(!while_shown);
        assert_eq!(reads.load(Ordering::SeqCst), opened, "no read of the file");
    }
}

#[test]
fn a_cancel_of_another_call_changes_nothing() {
    let (engine, shown, go) = blocking_picker();
    let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
    let ticket = driver.call(PICK, any_file());
    let cancel = next(&shown, "the picker shows");
    engine.cancel(ticket.id() + 1);
    assert!(!cancel.is_cancelled());
    go.send(()).expect("the picker waits");
    assert_eq!(ticket.answer(), Ok(closed_reply()));
}

#[test]
fn a_cancel_stops_a_running_read() {
    /// Says when it is read, waits for `go`, and gives a byte.
    struct Slow {
        read_to: Sender<()>,
        go: Arc<Mutex<Receiver<()>>>,
    }
    impl Read for Slow {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let _ = self.read_to.send(());
            let go = self.go.lock().unwrap_or_else(PoisonError::into_inner);
            next(&go, "the test cancels");
            buf[0] = b'x';
            Ok(1)
        }
    }
    let (read_to, read) = mpsc::channel();
    let (go, go_from) = mpsc::channel();
    let go_from = Arc::new(Mutex::new(go_from));
    let driver = HalfDriver::new(engine(move |_, _| {
        let (read_to, go) = (read_to.clone(), Arc::clone(&go_from));
        picked(move |reader| reader.read("", None, None, &mut Slow { read_to, go }))
    }));
    let ticket = driver.call(PICK, any_file());
    next(&read, "the first read runs");
    driver.cancel(&ticket);
    driver.wait_for_hooks();
    go.send(()).expect("the read waits");
    driver.wait_for_calls();
    assert_eq!(ticket.try_answer(), None);
    assert!(read.try_recv().is_err(), "no read after the cancel");
}

#[test]
fn the_hooks_return_while_the_picker_blocks() {
    let (engine, shown, go) = blocking_picker();
    let driver = HalfDriver::new(engine);
    let ticket = driver.call(PICK, any_file());
    let cancel = next(&shown, "the picker shows");
    driver.cancel(&ticket);
    driver.wait_for_hooks();
    assert!(cancel.is_cancelled());
    // The cancelled pick's picker is still up, as Android's, so another is busy.
    let second = driver.call(PICK, any_file()).answer();
    assert_eq!(second, Err(answered(ErrorCode::Busy)));
    driver.close();
    driver.wait_for_hooks();
    go.send(()).expect("the picker waits");
    driver.wait_for_calls();
}

#[test]
fn a_close_cancels_the_pick() {
    let (engine, shown, go) = blocking_picker();
    let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
    let _ticket = driver.call(PICK, any_file());
    let cancel = next(&shown, "the picker shows");
    // By hand: the driver's close runs the call's `cancel` first.
    engine.close();
    assert!(cancel.is_cancelled());
    go.send(()).expect("the picker waits");
}

#[test]
fn a_source_keeps_no_hook_past_its_pick() {
    let held = Arc::new(());
    let in_hook = Arc::clone(&held);
    let driver = HalfDriver::new(engine(move |_, cancel| {
        let (held, inner) = (Arc::clone(&in_hook), cancel.clone());
        cancel.on_cancel(move || drop((held, inner)));
        Ok(Shown::Closed)
    }));
    driver.call(PICK, any_file()).answer().expect("closed");
    // The test's own and the source's.
    assert_eq!(Arc::strong_count(&held), 2);
}

#[test]
fn debug_shows_no_content() {
    let engine = engine(|_, _| Ok(Shown::Closed));
    assert_eq!(
        format!("{engine:?}"),
        "FilePickerEngine { picking: false, .. }"
    );
    let cancel = PickCancel::new();
    assert_eq!(format!("{cancel:?}"), "PickCancel { cancelled: false }");
    let item = picked(|_| Err(PluginError::Missing)).expect("shown");
    assert_eq!(format!("{item:?} {:?}", Shown::Closed), "Picked(..) Closed");
}
