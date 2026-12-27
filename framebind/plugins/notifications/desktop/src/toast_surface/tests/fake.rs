//! A Windows of the tests' own: a notification center, a schedule and a registry, which refuse,
//! hang and are late as a test says. Its clock moves by the surface's own waits and by the test.
//!
//! It carries out the program's calls in their order. Its scheduler is not in that line: one that is
//! due arrives by itself, on top of what was shown meanwhile.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use framebind_plugin_notifications::NotificationId;

use crate::toast_rules::content::Toast;
use crate::toast_rules::identity::tests::FakeRegistry;
use crate::toast_rules::identity::{AppId, ClassId, NoRegistry, UserRegistry};
use crate::toast_surface::{NoToast, Toasts, Waiting};
use crate::toast_taps::{ServedClass, TapDoor};

pub(crate) const APP_ID: &str = "com.example.notes";

/// A hang guard only.
const HANG_GUARD: Duration = Duration::from_secs(10);

/// A call of the surface's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Call {
    IsOn,
    Show,
    Schedule,
    Remove,
    RemoveEvery,
    Shown,
    Unschedule,
    OpenSettings,
    Serve,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) id: u32,
    pub(crate) title: String,
    pub(crate) text: Option<String>,
    pub(crate) is_silent: bool,
    pub(crate) launch: String,
}

pub(crate) struct State {
    pub(crate) app_id: Option<String>,
    pub(super) title: Option<String>,
    pub(super) path: Option<String>,
    pub(super) is_on: bool,
    /// What the notification center has.
    pub(super) center: Vec<Notice>,
    /// What waits for its time, and that time.
    pub(super) schedule: Vec<(Notice, u32)>,
    /// What is on its way to the center, in neither list, and when it is there.
    on_the_way: Vec<(Notice, u32)>,
    /// What the scheduler brings by itself, in neither list, and when it is there.
    arriving: Vec<(Notice, u32)>,
    /// What an earlier run of the app scheduled. Such a one is there at once as it comes due: the
    /// half cannot know of it, and the README says so.
    of_earlier_runs: Vec<Notice>,
    /// How long each call takes.
    pub(super) call_ms: u32,
    /// What is removed this shortly before its time comes all the same.
    pub(super) early_ms: u32,
    /// What the center removes, and when.
    leaving: Vec<(u32, u32)>,
    now_ms: u32,
    /// How long a post is on its way, and how long a removal takes.
    pub(super) landing_ms: u32,
    pub(super) removal_ms: u32,
    /// How many removals do nothing and say nothing.
    pub(super) removals_ignored: u32,
    /// The call that is refused.
    pub(super) refused: Option<Call>,
    /// The call that does not return, until this is another one.
    pub(crate) hangs: Option<Call>,
    pub(crate) calls: Vec<Call>,
    pub(super) title_reads: u32,
    pub(crate) app_id_reads: u32,
    pub(super) paused_ms: u32,
    /// The classes that are served, each with its number and its door.
    pub(crate) served: Vec<(ClassId, u32, Arc<dyn TapDoor>)>,
    /// How many classes were served, and how many are refused before one is.
    pub(crate) serves: u32,
    pub(crate) serves_refused: u32,
    /// How often the window was raised, and how often that panics first.
    pub(crate) raised: u32,
    pub(crate) raise_panics: u32,
}

impl State {
    fn put(&mut self, notice: Notice) {
        self.center.retain(|other| other.id != notice.id);
        self.center.push(notice);
    }

    /// Carries out what is due.
    fn settle(&mut self) {
        let now = self.now_ms;
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.schedule)
            .into_iter()
            .partition(|(_, at)| *at <= now);
        self.schedule = later;
        for (notice, _) in due {
            self.arrive(notice);
        }
        let (there, coming): (Vec<_>, Vec<_>) = std::mem::take(&mut self.arriving)
            .into_iter()
            .partition(|(_, at)| *at <= now);
        self.arriving = coming;
        for (notice, _) in there {
            self.put(notice);
        }
        let (landed, flying): (Vec<_>, Vec<_>) = std::mem::take(&mut self.on_the_way)
            .into_iter()
            .partition(|(_, at)| *at <= now);
        self.on_the_way = flying;
        for (notice, _) in landed {
            self.put(notice);
        }
        let (gone, staying): (Vec<_>, Vec<_>) = std::mem::take(&mut self.leaving)
            .into_iter()
            .partition(|(_, at)| *at <= now);
        self.leaving = staying;
        for (id, _) in gone {
            self.center.retain(|notice| notice.id != id);
        }
    }

    /// Puts a toast on its way. What is on its way with the same id is there before it.
    fn send(&mut self, notice: Notice) {
        let (same, other): (Vec<_>, Vec<_>) = std::mem::take(&mut self.on_the_way)
            .into_iter()
            .partition(|(flying, _)| flying.id == notice.id);
        self.on_the_way = other;
        for (flying, _) in same {
            self.put(flying);
        }
        if self.landing_ms == 0 {
            self.put(notice);
        } else {
            self.on_the_way
                .push((notice, self.now_ms + self.landing_ms));
        }
    }

    /// Removes `id` from the center, now or later. What is on its way is not there yet, and stays.
    fn leave(&mut self, id: u32) {
        if self.removals_ignored > 0 {
            self.removals_ignored -= 1;
            return;
        }
        self.leaving.push((id, self.now_ms + self.removal_ms));
        self.settle();
    }

    /// Carries out the removals of `id` that were asked for, since a later call comes now.
    fn finish_leaving(&mut self, id: u32) {
        let count = self.leaving.len();
        self.leaving.retain(|(leaving, _)| *leaving != id);
        if self.leaving.len() < count {
            self.center.retain(|notice| notice.id != id);
        }
    }

    pub(super) fn pass(&mut self, ms: u32) {
        self.now_ms += ms;
        self.settle();
    }

    /// The time of the scheduled one at `index` comes.
    pub(super) fn come_due(&mut self, index: usize) {
        let (notice, _) = self.schedule.remove(index);
        self.arrive(notice);
    }

    /// The scheduler brings a toast, by itself.
    fn arrive(&mut self, notice: Notice) {
        if self.landing_ms == 0 || self.of_earlier_runs.contains(&notice) {
            self.put(notice);
        } else {
            self.arriving.push((notice, self.now_ms + self.landing_ms));
        }
    }

    /// The app starts again.
    pub(super) fn begin_run(&mut self) {
        let scheduled = self.schedule.iter().map(|(notice, _)| notice.clone());
        self.of_earlier_runs = scheduled.collect();
    }

    /// Everything is there at once.
    pub(super) fn land_all(&mut self) {
        for (notice, _) in std::mem::take(&mut self.on_the_way) {
            self.put(notice);
        }
        for (notice, _) in std::mem::take(&mut self.arriving) {
            self.put(notice);
        }
        for (id, _) in std::mem::take(&mut self.leaving) {
            self.center.retain(|notice| notice.id != id);
        }
    }
}

pub(crate) struct Desk {
    state: Mutex<State>,
    changed: Condvar,
    /// The moment at which its clock says 0.
    start: Instant,
    pub(super) registry: FakeRegistry,
}

/// The handle that a surface owns and a test shares.
#[derive(Clone)]
pub(crate) struct FakeWindows(Arc<Desk>);

impl FakeWindows {
    pub(crate) fn new() -> FakeWindows {
        FakeWindows(Arc::new(Desk {
            state: Mutex::new(State {
                app_id: Some(APP_ID.to_owned()),
                title: Some("Notes".to_owned()),
                path: Some(r"C:\Programs\notes.exe".to_owned()),
                is_on: true,
                center: Vec::new(),
                schedule: Vec::new(),
                on_the_way: Vec::new(),
                arriving: Vec::new(),
                of_earlier_runs: Vec::new(),
                call_ms: 0,
                early_ms: 0,
                leaving: Vec::new(),
                now_ms: 0,
                landing_ms: 0,
                removal_ms: 0,
                removals_ignored: 0,
                refused: None,
                hangs: None,
                calls: Vec::new(),
                title_reads: 0,
                app_id_reads: 0,
                paused_ms: 0,
                served: Vec::new(),
                serves: 0,
                serves_refused: 0,
                raised: 0,
                raise_panics: 0,
            }),
            changed: Condvar::new(),
            start: Instant::now(),
            registry: FakeRegistry::default(),
        }))
    }

    pub(crate) fn registry(&self) -> &FakeRegistry {
        &self.0.registry
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads or changes the state, and wakes what hangs.
    pub(crate) fn with<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let result = change(&mut self.lock());
        self.0.changed.notify_all();
        result
    }

    /// The titles in the center with their ids, in the order of the ids.
    pub(crate) fn titles(&self) -> Vec<(u32, String)> {
        let mut titles: Vec<_> = self.with(|state| {
            let each = state.center.iter();
            each.map(|notice| (notice.id, notice.title.clone()))
                .collect()
        });
        titles.sort();
        titles
    }

    /// Takes note of a call, and holds or refuses it.
    fn begin(&self, call: Call) -> Result<MutexGuard<'_, State>, NoToast> {
        let mut state = self.lock();
        state.calls.push(call);
        self.0.changed.notify_all();
        let hangs = |state: &mut State| state.hangs == Some(call);
        let (mut state, _) = self
            .0
            .changed
            .wait_timeout_while(state, HANG_GUARD, hangs)
            .unwrap_or_else(PoisonError::into_inner);
        let call_ms = state.call_ms;
        state.pass(call_ms);
        if state.refused == Some(call) {
            return Err(NoToast);
        }
        Ok(state)
    }
}

fn notice(toast: &Toast<'_>) -> Notice {
    Notice {
        id: toast.id.number(),
        title: toast.title.as_str().to_owned(),
        text: toast.text.as_ref().map(|text| text.as_str().to_owned()),
        is_silent: toast.is_silent,
        launch: toast.launch.clone(),
    }
}

impl UserRegistry for FakeWindows {
    fn read(&self, key: &str, value: Option<&str>) -> Option<String> {
        self.0.registry.read(key, value)
    }

    fn write(&self, key: &str, value: Option<&str>, text: &str) -> Result<(), NoRegistry> {
        self.0.registry.write(key, value, text)
    }

    fn remove_key(&self, key: &str) -> Result<(), NoRegistry> {
        self.0.registry.remove_key(key)
    }
}

impl Toasts for FakeWindows {
    fn app_id(&self) -> Option<String> {
        self.with(|state| {
            state.app_id_reads += 1;
            state.app_id.clone()
        })
    }

    fn window_title(&self) -> Option<String> {
        let mut state = self.lock();
        state.title_reads += 1;
        state.title.clone()
    }

    fn program_path(&self) -> Option<String> {
        self.lock().path.clone()
    }

    fn new_class(&self) -> Option<ClassId> {
        ClassId::new(7)
    }

    fn is_on(&self, _app: &AppId) -> Result<bool, NoToast> {
        Ok(self.begin(Call::IsOn)?.is_on)
    }

    fn show(&self, _app: &AppId, toast: &Toast<'_>) -> Result<(), NoToast> {
        let mut state = self.begin(Call::Show)?;
        state.finish_leaving(toast.id.number());
        state.send(notice(toast));
        Ok(())
    }

    fn schedule(&self, _app: &AppId, toast: &Toast<'_>, after_ms: u32) -> Result<(), NoToast> {
        let mut state = self.begin(Call::Schedule)?;
        state.finish_leaving(toast.id.number());
        let at = state.now_ms + after_ms;
        state.schedule.push((notice(toast), at));
        Ok(())
    }

    fn remove(&self, _app: &AppId, id: NotificationId) -> Result<(), NoToast> {
        self.begin(Call::Remove)?.leave(id.number());
        Ok(())
    }

    fn remove_every(&self, _app: &AppId) -> Result<(), NoToast> {
        let mut state = self.begin(Call::RemoveEvery)?;
        let ids: Vec<u32> = state.center.iter().map(|notice| notice.id).collect();
        for id in ids {
            state.leave(id);
        }
        Ok(())
    }

    fn shown(&self, _app: &AppId) -> Result<Vec<NotificationId>, NoToast> {
        let state = self.begin(Call::Shown)?;
        let ids = state.center.iter().map(|notice| notice.id);
        Ok(ids.map(NotificationId::new).collect())
    }

    fn unschedule(&self, _app: &AppId, ids: &[NotificationId]) -> Result<Vec<Waiting>, NoToast> {
        let mut state = self.begin(Call::Unschedule)?;
        let is_named = |(notice, _): &(Notice, u32)| ids.iter().any(|id| id.number() == notice.id);
        let (named, others): (Vec<_>, Vec<_>) = std::mem::take(&mut state.schedule)
            .into_iter()
            .partition(is_named);
        state.schedule = others;
        let is_refused = !named.is_empty() && state.removals_ignored > 0;
        let mut found = Vec::new();
        for (notice, at) in named {
            found.push(Waiting {
                id: NotificationId::new(notice.id),
                due: self.0.start + Duration::from_millis(at.into()),
                is_refused,
            });
            if is_refused {
                state.schedule.push((notice, at));
            } else if at <= state.now_ms + state.early_ms {
                state.arrive(notice);
            }
        }
        state.removals_ignored -= u32::from(is_refused);
        Ok(found)
    }

    fn open_settings(&self) -> Result<(), NoToast> {
        self.begin(Call::OpenSettings).map(drop)
    }

    fn serve(&self, class: ClassId, door: Arc<dyn TapDoor>) -> Result<ServedClass, NoToast> {
        // Its hold is the fake's; a refusal is counted below.
        drop(self.begin(Call::Serve)?);
        self.with(|state| {
            if state.serves_refused > 0 {
                state.serves_refused -= 1;
                return Err(NoToast);
            }
            state.serves += 1;
            state.served.push((class, state.serves, door));
            Ok(ServedClass(state.serves))
        })
    }

    fn revoke(&self, served: ServedClass) {
        // The door drops with the state free, as COM would.
        let gone = self.with(|state| {
            let at = state
                .served
                .iter()
                .position(|(_, number, _)| *number == served.0);
            state.served.remove(at.expect("a class that is served"))
        });
        drop(gone);
    }

    fn raise_window(&self) {
        let panics = self.with(|state| {
            state.raised += 1;
            let panics = state.raise_panics > 0;
            state.raise_panics = state.raise_panics.saturating_sub(1);
            panics
        });
        assert!(!panics, "a window that panics");
    }

    fn now(&self) -> Instant {
        self.0.start + Duration::from_millis(self.lock().now_ms.into())
    }

    fn pause(&self, time: Duration) {
        let ms = u32::try_from(time.as_micros().div_ceil(1_000)).expect("a short wait");
        self.with(|state| {
            state.paused_ms += ms;
            state.pass(ms);
        });
    }
}

impl FakeWindows {
    /// Waits until `is_so` for the state, whose every change is told. The time is a hang guard.
    pub(crate) fn wait_until(&self, what: &str, is_so: impl Fn(&State) -> bool) {
        let waits = |state: &mut State| !is_so(state);
        let (state, _) = self
            .0
            .changed
            .wait_timeout_while(self.lock(), HANG_GUARD, waits)
            .unwrap_or_else(PoisonError::into_inner);
        let holds = is_so(&state);
        drop(state);
        assert!(holds, "{what}");
    }
}
