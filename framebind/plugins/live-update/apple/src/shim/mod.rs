//! ActivityKit, through the C functions of the app's Swift code:
//! `include/framebind_live_activity.h` declares them and says what each does. ActivityKit has a
//! Swift interface only.
//!
//! The functions are a table, [`Functions`], so that the tests run this module over functions of
//! their own. An iPhone app links the Swift ones, or does not link.
//!
//! **A completion carries a number,** never an address. [`Calls`] holds what each waiting call's
//! completion runs, and gives it out once. A completion that comes twice, for a call that was
//! forgotten or for no call at all does nothing, whatever the app's Swift code does.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::{Mutex, MutexGuard, PoisonError};

use framebind_notice_center::wait::Done;
use framebind_text::unwind::drop_panic_payload;

use crate::activity::{Activities, ActivityContent, Forget, Mark};

#[cfg(test)]
mod tests;

/// `FramebindLiveText`: UTF-8 with no final zero, borrowed for the call. `bytes` is null for no
/// text, and never for an empty one.
#[repr(C)]
struct Text {
    bytes: *const u8,
    len: usize,
}

impl Text {
    fn of(text: Option<&str>) -> Text {
        Text {
            bytes: text.map_or(ptr::null(), str::as_ptr),
            len: text.map_or(0, str::len),
        }
    }
}

/// `FramebindLiveContent`.
#[repr(C)]
struct Content {
    title: Text,
    text: Text,
    chip_text: Text,
    public_title: Text,
    segments: *const Mark,
    segment_count: usize,
    points: *const Mark,
    point_count: usize,
    progress_kind: i32,
    progress_value: u32,
    progress_max: u32,
    countdown_ms: u32,
    stale_after_ms: u32,
    lock_screen_is_public_form: bool,
}

impl Content {
    /// Pointers into `content`, which outlives every use of them.
    fn of(content: &ActivityContent<'_>) -> Content {
        Content {
            title: Text::of(Some(content.title)),
            text: Text::of(content.text),
            chip_text: Text::of(content.chip_text),
            public_title: Text::of(content.public_form.flatten()),
            segments: content.segments.as_ptr(),
            segment_count: content.segments.len(),
            points: content.points.as_ptr(),
            point_count: content.points.len(),
            progress_kind: content.progress_kind,
            progress_value: content.progress_value,
            progress_max: content.progress_max,
            countdown_ms: content.countdown_ms.unwrap_or(0),
            stale_after_ms: content.stale_after_ms,
            lock_screen_is_public_form: content.public_form.is_some(),
        }
    }
}

/// `framebind_live_completion`.
type Completion = extern "C" fn(call: u64, answer: i32);

/// The functions of `include/framebind_live_activity.h`. Whoever makes a table answers for each
/// function: it keeps the contract of that header, so that any thread may call it.
struct Functions {
    access: unsafe extern "C" fn() -> i32,
    show: unsafe extern "C" fn(u32, bool, *const Content, u64, Completion),
    end: unsafe extern "C" fn(u32, bool, u64, Completion),
    end_all: unsafe extern "C" fn(bool, u64, Completion),
    open_settings: unsafe extern "C" fn(),
}

#[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
unsafe extern "C" {
    fn framebind_live_activity_access() -> i32;
    fn framebind_live_activity_show(
        slot: u32,
        is_first: bool,
        content: *const Content,
        call: u64,
        completion: Completion,
    );
    fn framebind_live_activity_end_slot(
        slot: u32,
        holds_app: bool,
        call: u64,
        completion: Completion,
    );
    fn framebind_live_activity_end_every(holds_app: bool, call: u64, completion: Completion);
    fn framebind_live_activity_open_settings();
}

/// The app's Live Activities, over its Swift code.
pub(crate) struct SwiftActivities {
    functions: Functions,
}

#[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
impl SwiftActivities {
    pub(crate) fn new() -> SwiftActivities {
        SwiftActivities {
            functions: Functions {
                access: framebind_live_activity_access,
                show: framebind_live_activity_show,
                end: framebind_live_activity_end_slot,
                end_all: framebind_live_activity_end_every,
                open_settings: framebind_live_activity_open_settings,
            },
        }
    }
}

impl Activities for SwiftActivities {
    fn access(&self) -> i32 {
        // SAFETY: a function of the table, which takes nothing and may run on any thread.
        unsafe { (self.functions.access)() }
    }

    fn show(&self, slot: usize, is_first: bool, content: &ActivityContent<'_>, done: Done<i32>) {
        let content = Content::of(content);
        // With no room `done` is dropped, which ends the wait: the show failed.
        let Some(call) = CALLS.add_show(done) else {
            return;
        };
        // SAFETY: a function of the table. `content` and what it points to, borrowed by this
        // method, live until the call returns, and the function copies what it keeps.
        unsafe {
            (self.functions.show)(number(slot), is_first, &raw const content, call, completed);
        }
    }

    fn end(&self, slot: usize, holds_app: bool, done: Done<i32>) -> Forget {
        let call = CALLS.add_end(done);
        // SAFETY: a function of the table, which takes numbers, a flag and the completion.
        unsafe { (self.functions.end)(number(slot), holds_app, call, completed) }
        Box::new(move || drop(CALLS.take(call)))
    }

    fn end_all(&self, holds_app: bool, done: Done<i32>) -> Forget {
        let call = CALLS.add_end(done);
        // SAFETY: a function of the table, which takes a flag, a number and the completion.
        unsafe { (self.functions.end_all)(holds_app, call, completed) }
        Box::new(move || drop(CALLS.take(call)))
    }

    fn open_settings(&self) {
        // SAFETY: a function of the table, which takes nothing and may run on any thread.
        unsafe { (self.functions.open_settings)() }
    }
}

fn number(slot: usize) -> u32 {
    u32::try_from(slot).expect("a slot is under MAX_LIVE_UPDATES")
}

/// The most shows that wait for their completion, those whose wait gave up included: each keeps the
/// engine alive to end a post that lands late. One more is refused, and fails, with nothing asked of
/// ActivityKit, which has then left 16 calls unanswered.
const MAX_WAITING_SHOWS: usize = 16;

/// The calls of this process that wait for their completion.
static CALLS: Calls = Calls::new();

/// What the completion of each waiting call runs, by the call's number. It holds no text.
struct Calls {
    state: Mutex<CallsState>,
}

struct CallsState {
    /// The number given last. The first is 1, and none is given twice.
    last: u64,
    shows: BTreeMap<u64, Done<i32>>,
    /// At most one for each end that waits now: an end that gives up is taken out.
    ends: BTreeMap<u64, Done<i32>>,
}

impl Calls {
    const fn new() -> Calls {
        Calls {
            state: Mutex::new(CallsState {
                last: 0,
                shows: BTreeMap::new(),
                ends: BTreeMap::new(),
            }),
        }
    }

    /// No code of anyone else's runs under the lock, so a poisoned one is whole.
    fn lock(&self) -> MutexGuard<'_, CallsState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The number of a show whose completion runs `done`; `None` with `MAX_WAITING_SHOWS` waiting.
    fn add_show(&self, done: Done<i32>) -> Option<u64> {
        let mut state = self.lock();
        if state.shows.len() >= MAX_WAITING_SHOWS {
            // `done` is an argument, so it drops after the lock is free.
            return None;
        }
        state.last += 1;
        let call = state.last;
        state.shows.insert(call, done);
        Some(call)
    }

    fn add_end(&self, done: Done<i32>) -> u64 {
        let mut state = self.lock();
        state.last += 1;
        let call = state.last;
        state.ends.insert(call, done);
        call
    }

    /// What the completion of `call` runs, once. The caller runs or drops it with the lock free.
    fn take(&self, call: u64) -> Option<Done<i32>> {
        let mut state = self.lock();
        let show = state.shows.remove(&call);
        show.or_else(|| state.ends.remove(&call))
    }
}

/// Every call's completion. It catches a panic, so none unwinds into Swift's frames (guideline 53).
extern "C" fn completed(call: u64, answer: i32) {
    let ended = catch_unwind(AssertUnwindSafe(|| {
        if let Some(done) = CALLS.take(call) {
            done(answer);
        }
    }));
    if let Err(payload) = ended {
        drop_panic_payload(payload);
    }
}
