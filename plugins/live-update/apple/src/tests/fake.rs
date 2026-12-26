//! A notification center and Live Activities with no system behind them. Each answers at once,
//! inside the call, unless the test holds that answer back.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::activity::{ACCESS_ON, ANSWER_DONE, Activities, ActivityContent, Forget, Mark};
use crate::notifier::{Center, Notice, NoticeId, PostAnswer};
use crate::tests::{LONG, lock};
use crate::wait::Done;

/// What a half asked its fake, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Status,
    Authorization,
    Delegate,
    Post,
    List,
    Remove,
}

/// A notification as it was posted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Posted {
    pub(crate) slot: usize,
    pub(crate) is_first: bool,
    pub(crate) title: String,
    pub(crate) body: Option<String>,
}

pub(crate) struct CenterState {
    pub(crate) is_available: bool,
    pub(crate) status: isize,
    pub(crate) post_answer: PostAnswer,
    /// The one question whose answers are held back, and those answers.
    pub(crate) holds: Option<Asked>,
    held: Vec<Box<dyn FnOnce() + Send>>,
    /// How many removals the system takes until it carries one out.
    pub(crate) removals_ignored: usize,
    pub(crate) list: Vec<NoticeId>,
    pub(crate) asked: Vec<Asked>,
    pub(crate) posted: Vec<Posted>,
    pub(crate) removed: Vec<Vec<usize>>,
}

pub(crate) struct FakeCenter {
    state: Mutex<CenterState>,
    changed: Condvar,
}

impl FakeCenter {
    /// A center of an app that may post.
    pub(crate) fn new() -> FakeCenter {
        FakeCenter::with(|_| {})
    }

    pub(crate) fn with(change: impl FnOnce(&mut CenterState)) -> FakeCenter {
        let mut state = CenterState {
            is_available: true,
            status: 2,
            post_answer: PostAnswer::Posted,
            holds: None,
            held: Vec::new(),
            removals_ignored: 0,
            list: Vec::new(),
            asked: Vec::new(),
            posted: Vec::new(),
            removed: Vec::new(),
        };
        change(&mut state);
        FakeCenter {
            state: Mutex::new(state),
            changed: Condvar::new(),
        }
    }

    pub(crate) fn read<T>(&self, read: impl FnOnce(&mut CenterState) -> T) -> T {
        read(&mut lock(&self.state))
    }

    /// The system answers what it held back.
    pub(crate) fn release(&self) {
        let held = self.read(|state| {
            state.holds = None;
            std::mem::take(&mut state.held)
        });
        for answer in held {
            answer();
        }
    }

    /// The system drops what it held back, unanswered.
    pub(crate) fn drop_held(&self) {
        let held = self.read(|state| std::mem::take(&mut state.held));
        drop(held);
    }

    pub(crate) fn wait_until(&self, is_so: impl Fn(&CenterState) -> bool) {
        let state = lock(&self.state);
        let waited = self
            .changed
            .wait_timeout_while(state, LONG, |state| !is_so(state));
        let (_state, timeout) = waited.expect("the fake's lock");
        assert!(!timeout.timed_out(), "the half does it");
    }

    /// Records the question, and answers it now or, when it is held, at `release`.
    fn answer(&self, asked: Asked, answer: impl FnOnce() + Send + 'static) {
        let mut state = lock(&self.state);
        state.asked.push(asked);
        if state.holds == Some(asked) {
            state.held.push(Box::new(answer));
            drop(state);
            self.changed.notify_all();
            return;
        }
        drop(state);
        self.changed.notify_all();
        answer();
    }
}

impl Center for FakeCenter {
    fn is_available(&self) -> bool {
        self.read(|state| state.is_available)
    }

    fn read_status(&self, done: Done<isize>) {
        let status = self.read(|state| state.status);
        self.answer(Asked::Status, move || done(status));
    }

    fn request_authorization(&self, done: Done<()>) {
        self.answer(Asked::Authorization, move || done(()));
    }

    fn install_delegate(&self, done: Done<()>) {
        self.answer(Asked::Delegate, move || done(()));
    }

    fn post(&self, notice: &Notice<'_>, done: Done<PostAnswer>) {
        let answer = self.read(|state| {
            state.posted.push(Posted {
                slot: notice.id.slot,
                is_first: notice.is_first,
                title: notice.title.to_owned(),
                body: notice.body.map(str::to_owned),
            });
            if state.post_answer == PostAnswer::Posted {
                state.list.retain(|id| id.slot != notice.id.slot);
                state.list.push(notice.id);
            }
            state.post_answer
        });
        self.answer(Asked::Post, move || done(answer));
    }

    fn list(&self, done: Done<Vec<NoticeId>>) {
        let list = self.read(|state| state.list.clone());
        self.answer(Asked::List, move || done(list));
    }

    fn remove(&self, slots: &[usize]) {
        self.read(|state| {
            state.removed.push(slots.to_vec());
            if state.removals_ignored > 0 {
                state.removals_ignored -= 1;
            } else {
                state.list.retain(|id| !slots.contains(&id.slot));
            }
        });
        self.answer(Asked::Remove, || {});
    }

    fn pause(&self, _millis: u32) {}
}

/// The content of an activity as it was shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShownActivity {
    pub(crate) slot: usize,
    pub(crate) is_first: bool,
    pub(crate) title: String,
    pub(crate) text: Option<String>,
    pub(crate) chip_text: Option<String>,
    pub(crate) public_form: Option<Option<String>>,
    /// The kind, the value and the end.
    pub(crate) progress: (i32, u32, u32),
    pub(crate) segments: Vec<(u32, u32)>,
    pub(crate) points: Vec<(u32, u32)>,
    pub(crate) countdown_ms: Option<u32>,
    pub(crate) stale_after_ms: u32,
}

pub(crate) struct ActivitiesState {
    pub(crate) access: i32,
    pub(crate) show_answer: i32,
    pub(crate) end_answer: i32,
    /// Whether the answers to shows are held back.
    pub(crate) holds_shows: bool,
    /// Whether the answers to ends are.
    pub(crate) holds_ends: bool,
    /// How many ends were forgotten.
    pub(crate) forgotten: Arc<AtomicUsize>,
    pub(crate) held: Vec<Done<i32>>,
    pub(crate) shown: Vec<ShownActivity>,
    /// The slots that were ended; `None` for every one.
    pub(crate) ended: Vec<Option<usize>>,
    pub(crate) settings_opened: usize,
}

pub(crate) struct FakeActivities {
    state: Mutex<ActivitiesState>,
    changed: Condvar,
}

impl FakeActivities {
    /// Live Activities that are on, with `change` made.
    pub(crate) fn with(change: impl FnOnce(&mut ActivitiesState)) -> FakeActivities {
        let mut state = ActivitiesState {
            access: ACCESS_ON,
            show_answer: ANSWER_DONE,
            end_answer: ANSWER_DONE,
            holds_shows: false,
            holds_ends: false,
            forgotten: Arc::default(),
            held: Vec::new(),
            shown: Vec::new(),
            ended: Vec::new(),
            settings_opened: 0,
        };
        change(&mut state);
        FakeActivities {
            state: Mutex::new(state),
            changed: Condvar::new(),
        }
    }

    pub(crate) fn read<T>(&self, read: impl FnOnce(&mut ActivitiesState) -> T) -> T {
        read(&mut lock(&self.state))
    }

    pub(crate) fn wait_until(&self, is_so: impl Fn(&ActivitiesState) -> bool) {
        let state = lock(&self.state);
        let waited = self
            .changed
            .wait_timeout_while(state, LONG, |state| !is_so(state));
        let (_state, timeout) = waited.expect("the fake's lock");
        assert!(!timeout.timed_out(), "the half does it");
    }

    fn end_of(&self, slot: Option<usize>, done: Done<i32>) -> Forget {
        let mut state = lock(&self.state);
        state.ended.push(slot);
        let answer = state.end_answer;
        let forgotten = Arc::clone(&state.forgotten);
        let done = if state.holds_ends {
            state.held.push(done);
            None
        } else {
            Some(done)
        };
        drop(state);
        self.changed.notify_all();
        if let Some(done) = done {
            done(answer);
        }
        Box::new(move || {
            forgotten.fetch_add(1, Ordering::SeqCst);
        })
    }
}

fn pairs(marks: &[Mark]) -> Vec<(u32, u32)> {
    marks.iter().map(|mark| (mark.at, mark.color)).collect()
}

impl Activities for FakeActivities {
    fn access(&self) -> i32 {
        self.read(|state| state.access)
    }

    fn show(&self, slot: usize, is_first: bool, content: &ActivityContent<'_>, done: Done<i32>) {
        let mut state = lock(&self.state);
        state.shown.push(ShownActivity {
            slot,
            is_first,
            title: content.title.to_owned(),
            text: content.text.map(str::to_owned),
            chip_text: content.chip_text.map(str::to_owned),
            public_form: content.public_form.map(|title| title.map(str::to_owned)),
            progress: (
                content.progress_kind,
                content.progress_value,
                content.progress_max,
            ),
            segments: pairs(&content.segments),
            points: pairs(&content.points),
            countdown_ms: content.countdown_ms,
            stale_after_ms: content.stale_after_ms,
        });
        if state.holds_shows {
            state.held.push(done);
            return;
        }
        let answer = state.show_answer;
        drop(state);
        done(answer);
    }

    fn end(&self, slot: usize, done: Done<i32>) -> Forget {
        self.end_of(Some(slot), done)
    }

    fn end_all(&self, done: Done<i32>) -> Forget {
        self.end_of(None, done)
    }

    fn open_settings(&self) {
        self.read(|state| state.settings_opened += 1);
    }
}
