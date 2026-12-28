//! The calls into the Swift functions, over functions of the test's own: what the pointers give, and
//! what a completion does that comes once, twice, late, at the same time as another, or for no call.

use std::cell::RefCell;
use std::mem::{offset_of, size_of};
use std::slice;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use framebind_core::Rgba;
use framebind_core::plugin::Writer;
use framebind_notice_center::testing::{self, FakeCenter};
use framebind_notice_center::wait::{Bound, ask};
use framebind_plugin_live_update::platform::{PostedContent, PostedLockScreen, SHOW};
use framebind_plugin_live_update::{Point, Progress, Segment};
use framebind_test::plugin::half::HalfDriver;

use super::{Calls, Completion, Content, Functions, MAX_WAITING_SHOWS, SwiftActivities, Text};
use crate::activity::{ANSWER_DONE, Activities, ActivityContent, Mark};
use crate::half::LiveUpdateHalf;
use crate::notice::{LiveOwner, NAMES};
use crate::surface::AppleSurface;
use crate::tests::LONG;

/// What the test's functions were given, on the test's own thread.
#[derive(Default)]
struct Given {
    calls: Vec<String>,
    texts: Vec<Option<String>>,
    marks: Vec<(u32, u32)>,
    /// Completions kept for later: the call's number and the function.
    kept: Vec<(u64, Completion)>,
}

thread_local! {
    static GIVEN: RefCell<Given> = RefCell::default();
}

fn note(call: String) {
    GIVEN.with_borrow_mut(|given| given.calls.push(call));
}

/// A copy of `text`, as Swift makes one.
unsafe fn copy_of(text: &Text) -> Option<String> {
    if text.bytes.is_null() {
        return None;
    }
    // SAFETY: the header: `len` bytes of UTF-8 that live until the call returns.
    let bytes = unsafe { slice::from_raw_parts(text.bytes, text.len) };
    Some(String::from_utf8(bytes.to_vec()).expect("UTF-8"))
}

unsafe fn marks_of(marks: *const Mark, count: usize) -> Vec<(u32, u32)> {
    // SAFETY: the header: `count` marks that live until the call returns; Rust's own pointer, so
    // it is aligned and not null for none.
    let marks = unsafe { slice::from_raw_parts(marks, count) };
    marks.iter().map(|mark| (mark.at, mark.color)).collect()
}

unsafe extern "C" fn access() -> i32 {
    2
}

unsafe extern "C" fn show(
    slot: u32,
    is_first: bool,
    content: *const Content,
    call: u64,
    completion: Completion,
) {
    // SAFETY: the header: one content that lives until this returns.
    let content = unsafe { &*content };
    note(format!(
        "show {slot} {is_first} {} {} {} {} {} {}",
        content.progress_kind,
        content.progress_value,
        content.progress_max,
        content.countdown_ms,
        content.stale_after_ms,
        content.lock_screen_is_public_form,
    ));
    let texts = [
        &content.title,
        &content.text,
        &content.chip_text,
        &content.public_title,
    ];
    GIVEN.with_borrow_mut(|given| {
        // SAFETY: the texts and the marks of a content that is alive.
        unsafe {
            given.texts = texts.map(|text| copy_of(text)).into();
            given.marks = marks_of(content.segments, content.segment_count);
            given
                .marks
                .extend(marks_of(content.points, content.point_count));
        }
        given.kept.push((call, completion));
    });
}

unsafe extern "C" fn end(slot: u32, _holds_app: bool, call: u64, completion: Completion) {
    note(format!("end {slot}"));
    completion(call, 0);
}

unsafe extern "C" fn end_all(_holds_app: bool, call: u64, completion: Completion) {
    note("end all".to_owned());
    completion(call, ANSWER_DONE);
}

unsafe extern "C" fn open_settings() {
    note("settings".to_owned());
}

fn activities() -> SwiftActivities {
    SwiftActivities {
        functions: Functions {
            access,
            show,
            end,
            end_all,
            open_settings,
        },
    }
}

fn kept() -> (u64, Completion) {
    GIVEN
        .with_borrow_mut(|given| given.kept.pop())
        .expect("a kept completion")
}

/// Calls a completion from another thread, as Swift does.
fn complete((call, completion): (u64, Completion), answer: i32) {
    let completed = thread::spawn(move || completion(call, answer));
    completed.join().expect("no panic leaves the completion");
}

/// Shows a live update, and counts what its completion runs.
fn counted_show() -> (Arc<AtomicUsize>, (u64, Completion)) {
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&runs);
    let content = ActivityContent::of(&PostedContent::new("T"));
    let done = move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
    };
    activities().show(0, true, &content, Box::new(done));
    (runs, kept())
}

fn journey() -> Progress {
    let color = Rgba(1, 2, 3, 4);
    Progress::Journey {
        value: 5,
        segments: vec![Segment { length: 10, color }],
        points: vec![Point { position: 7, color }],
    }
}

#[test]
fn swift_reads_what_rust_wrote() {
    let progress = journey();
    let mut content = PostedContent::new("Title é");
    content.text = Some("");
    content.progress = std::borrow::Cow::Borrowed(&progress);
    content.lock_screen = PostedLockScreen::ShownUnlessUserHidesContent {
        public_title: Some("Public"),
    };
    let answer = ask(|done| activities().show(3, true, &ActivityContent::of(&content), done));
    GIVEN.with_borrow(|given| {
        assert_eq!(given.calls, ["show 3 true 3 5 10 0 120000 true"]);
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            given.texts,
            [some("Title é"), some(""), None, some("Public")]
        );
        assert_eq!(given.marks, [(10, 0x0102_0304), (7, 0x0102_0304)]);
    });
    complete(kept(), ANSWER_DONE);
    assert_eq!(answer.wait(&Bound::of(LONG)), Some(ANSWER_DONE));
}

#[test]
fn a_completion_outlives_the_wait() {
    let (late_to, late) = channel();
    let content = ActivityContent::of(&PostedContent::new("T"));
    let answer = ask(|done| {
        let done = move |answer| {
            let _ = late_to.send(answer);
            done(answer);
        };
        activities().show(0, false, &content, Box::new(done));
    });
    assert_eq!(answer.wait(&Bound::of(Duration::ZERO)), None);
    complete(kept(), ANSWER_DONE);
    assert_eq!(late.try_recv(), Ok(ANSWER_DONE), "the late post is told of");
}

#[test]
fn a_panic_stays_in_the_completion() {
    let content = ActivityContent::of(&PostedContent::new("T"));
    activities().show(0, true, &content, Box::new(|_| panic!("a call's fault")));
    complete(kept(), ANSWER_DONE);
}

#[test]
fn each_call_reaches_its_function() {
    let activities = activities();
    assert_eq!(activities.access(), 2);
    activities.open_settings();
    let bound = Bound::of(LONG);
    let end = ask(|done| drop(activities.end(2, true, done)));
    assert_eq!(end.wait(&bound), Some(0));
    let end_all = ask(|done| drop(activities.end_all(true, done)));
    assert_eq!(end_all.wait(&bound), Some(ANSWER_DONE));
    let calls = GIVEN.with_borrow(|given| given.calls.clone());
    assert_eq!(calls, ["settings", "end 2", "end all"]);
}

#[test]
fn a_second_completion_does_nothing() {
    let (runs, call) = counted_show();
    complete(call, ANSWER_DONE);
    complete(call, ANSWER_DONE);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[test]
fn two_completions_at_once_run_one() {
    let (runs, (call, completion)) = counted_show();
    let start = Barrier::new(2);
    thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                start.wait();
                completion(call, ANSWER_DONE);
            });
        }
    });
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[test]
fn an_unknown_call_does_nothing() {
    let (runs, (call, completion)) = counted_show();
    for unknown in [0, u64::MAX] {
        complete((unknown, completion), ANSWER_DONE);
    }
    assert_eq!(runs.load(Ordering::SeqCst), 0);
    complete((call, completion), ANSWER_DONE);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[test]
fn a_forgotten_end_tells_nothing() {
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&runs);
    unsafe extern "C" fn silent_end(
        _slot: u32,
        _holds_app: bool,
        call: u64,
        completion: Completion,
    ) {
        GIVEN.with_borrow_mut(|given| given.kept.push((call, completion)));
    }
    let mut activities = activities();
    activities.functions.end = silent_end;
    let done = move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
    };
    let forget = activities.end(1, true, Box::new(done));
    assert_ne!(kept_number(), 0, "a number of its own");
    forget();
    complete(kept(), ANSWER_DONE);
    assert_eq!(runs.load(Ordering::SeqCst), 0);
    assert_eq!(Arc::strong_count(&runs), 1, "its end is gone");
}

fn kept_number() -> u64 {
    GIVEN.with_borrow(|given| given.kept.last().expect("a kept completion").0)
}

/// A half whose show gave up is dropped, and Swift completes the show then, twice.
#[test]
fn a_completion_outlives_the_half() {
    let center = Arc::new(FakeCenter::new());
    let owner = Arc::new(LiveOwner);
    let notices = testing::notices(&center, NAMES, owner, LONG);
    let notices = notices.expect("the center's one plugin");
    let surface = AppleSurface::new(notices, Some(Arc::new(keeping_activities())))
        .with_shim_wait(Duration::ZERO);
    let half = Arc::new(LiveUpdateHalf::with_surface(Some(surface)));
    let gone = Arc::downgrade(&half);
    let driver = HalfDriver::new(half);
    let mut show = Writer::new();
    show.u32(1)
        .str("T")
        .none()
        .none()
        .u8(0)
        .none()
        .u8(0)
        .u32(60_000);
    assert!(driver.call(SHOW, show.finish()).answer().is_err());
    let calls = KEPT_BY_ALL.lock().expect("no panic").split_off(0);
    let ends = ENDS.load(Ordering::SeqCst);
    driver.close();
    driver.wait_for_hooks();
    drop(driver);
    wait_until(|| gone.strong_count() == 0);
    for call in [calls[0], calls[0]] {
        complete(call, ANSWER_DONE);
    }
    // The late post is ended, by the engine that its completion kept.
    wait_until(|| ENDS.load(Ordering::SeqCst) > ends);
}

fn wait_until(is_so: impl Fn() -> bool) {
    let started = Instant::now();
    while !is_so() {
        assert!(started.elapsed() < LONG, "it comes to that");
        thread::yield_now();
    }
}

/// The shows that a half's own threads made, for `a_completion_outlives_the_half` alone.
static KEPT_BY_ALL: Mutex<Vec<(u64, Completion)>> = Mutex::new(Vec::new());
static ENDS: AtomicUsize = AtomicUsize::new(0);

fn keeping_activities() -> SwiftActivities {
    unsafe extern "C" fn keep(
        _slot: u32,
        _is_first: bool,
        _content: *const Content,
        call: u64,
        completion: Completion,
    ) {
        KEPT_BY_ALL
            .lock()
            .expect("no panic")
            .push((call, completion));
    }
    unsafe extern "C" fn end(_slot: u32, _holds_app: bool, call: u64, completion: Completion) {
        ENDS.fetch_add(1, Ordering::SeqCst);
        completion(call, ANSWER_DONE);
    }
    unsafe extern "C" fn end_all(_holds_app: bool, call: u64, completion: Completion) {
        ENDS.fetch_add(1, Ordering::SeqCst);
        completion(call, ANSWER_DONE);
    }
    let mut activities = activities();
    activities.functions.show = keep;
    activities.functions.end = end;
    activities.functions.end_all = end_all;
    activities
}

#[test]
fn unanswered_shows_have_a_bound() {
    let calls = Calls::new();
    let numbers: Vec<_> = (0..MAX_WAITING_SHOWS)
        .map(|_| calls.add_show(Box::new(|_| {})).expect("room"))
        .collect();
    assert_eq!(calls.add_show(Box::new(|_| {})), None);
    let end = calls.add_end(Box::new(|_| {}));
    assert!(!numbers.contains(&end), "an end always has room");
    drop(calls.take(numbers[3]));
    assert!(calls.add_show(Box::new(|_| {})).is_some());
}

/// Each field's place, and that the header asserts the same for C.
#[test]
fn the_layout_is_the_headers() {
    const HEADER: &str = include_str!("../../include/framebind_live_activity.h");
    let sizes = [
        ("FramebindLiveText", size_of::<Text>()),
        ("FramebindLiveMark", size_of::<Mark>()),
        ("FramebindLiveContent", size_of::<Content>()),
    ];
    for (name, size) in sizes {
        let assert = format!("static_assert(sizeof({name}) == {size}, ");
        assert!(HEADER.contains(&assert), "{assert}");
    }
    macro_rules! offsets {
        ($name:literal, $of:ty: $($field:ident)*) => {
            [$(($name, stringify!($field), offset_of!($of, $field))),*].as_slice()
        };
    }
    let offsets = [
        offsets!("FramebindLiveText", Text: bytes len),
        offsets!("FramebindLiveMark", Mark: at color),
        offsets!("FramebindLiveContent", Content: title text chip_text public_title segments
            segment_count points point_count progress_kind progress_value progress_max countdown_ms
            stale_after_ms lock_screen_is_public_form),
    ]
    .concat();
    for (name, field, offset) in &offsets {
        let assert = format!("static_assert(offsetof({name}, {field}) == {offset}, ");
        assert!(HEADER.contains(&assert), "{assert}");
    }
    assert_eq!(
        HEADER.matches("static_assert(offsetof(").count(),
        offsets.len()
    );
}
