//! Live Activities with no system behind them. They answer at once, inside the call, unless the test
//! holds that answer back. The notification center's fake is the shared crate's.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use framebind_notice_center::wait::Done;

use crate::activity::{ACCESS_ON, ANSWER_DONE, Activities, ActivityContent, Forget, Mark};
use crate::tests::{LONG, lock};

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
    /// What it is from the first show on.
    pub(crate) access_after_a_show: Option<i32>,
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
    /// Whether each of them was given a background task.
    pub(crate) held_app: Vec<bool>,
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
            access_after_a_show: None,
            show_answer: ANSWER_DONE,
            end_answer: ANSWER_DONE,
            holds_shows: false,
            holds_ends: false,
            forgotten: Arc::default(),
            held: Vec::new(),
            shown: Vec::new(),
            ended: Vec::new(),
            held_app: Vec::new(),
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

    fn end_of(&self, slot: Option<usize>, holds_app: bool, done: Done<i32>) -> Forget {
        let mut state = lock(&self.state);
        state.ended.push(slot);
        state.held_app.push(holds_app);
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
        state.access = state.access_after_a_show.unwrap_or(state.access);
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

    fn end(&self, slot: usize, holds_app: bool, done: Done<i32>) -> Forget {
        self.end_of(Some(slot), holds_app, done)
    }

    fn end_all(&self, holds_app: bool, done: Done<i32>) -> Forget {
        self.end_of(None, holds_app, done)
    }

    fn open_settings(&self) {
        self.read(|state| state.settings_opened += 1);
    }
}
