//! A fake notification center for the halves' tests. It answers inside the call, unless the test
//! holds the answer back.
//!
//! Its clock moves only with [`FakeCenter::pass_time`]. Delivery and the age of a removal are
//! measured by it. The time limits of a half's calls are real time.

use std::fmt;
use std::num::NonZeroU32;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::background::EndTask;
use crate::names::Names;
use crate::notices::{Center, Kind, NoticeId, Notices, Post, Scope};
use crate::owners::{
    DelegatePlace, Delivered, NoticeOwner, Owners, Presentation, RegisterError, claim_delegate,
    notice_id,
};
use crate::wait::Done;

pub use crate::notices::PostAnswer;
pub use crate::owners::DelegateHolder;

/// Only guards against a hang.
pub(crate) const LONG: Duration = Duration::from_secs(10);

/// `Notices::new` on `center`, where no call waits longer than `wait`. Several plugins may share a
/// center.
///
/// # Errors
///
/// Same as `Notices::new`.
pub fn notices(
    center: &Arc<FakeCenter>,
    names: Names,
    owner: Arc<dyn NoticeOwner>,
    wait: Duration,
) -> Result<Notices, RegisterError> {
    Notices::on(center_of(center, names), names, owner, [wait, wait])
}

pub(crate) fn center_of(center: &Arc<FakeCenter>, names: Names) -> Arc<dyn Center> {
    Arc::new(PluginCenter {
        center: Arc::clone(center),
        owners: center.owners(),
        names,
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a half asked its center.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The authorization status.
    Status,
    /// The question to the user.
    Authorization,
    /// Setting the delegate.
    Delegate,
    /// A post.
    Post,
    /// The list of what is on screen.
    List,
    /// The list of what is scheduled.
    ListScheduled,
    /// A removal.
    Remove,
    /// The settings page.
    Settings,
}

/// A notification as it was posted. `Debug` prints the lengths of its texts.
#[derive(Clone, PartialEq, Eq)]
pub struct Posted {
    /// The slot it was posted in.
    pub slot: usize,
    /// Whether it was posted as a first show.
    pub is_first: bool,
    /// The title.
    pub title: String,
    /// The text.
    pub body: Option<String>,
}

impl fmt::Debug for Posted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Posted")
            .field("slot", &self.slot)
            .field("is_first", &self.is_first)
            .field("title_bytes", &self.title.len())
            .field("body_bytes", &self.body.as_ref().map(String::len))
            .finish()
    }
}

/// The parts of a post that [`Posted`] leaves out.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PostedDetails {
    /// The time until it is delivered, in milliseconds. `None` for at once.
    pub after_ms: Option<u32>,
    /// Whether it raises a banner.
    pub raises_banner: bool,
    /// Whether it plays the system's sound.
    pub has_sound: bool,
    /// The name of its group.
    pub thread: Option<String>,
    /// The number that comes back with a tap.
    pub place: Option<u32>,
}

/// What a [`FakeCenter`] answers, and what it was asked.
#[derive(Debug)]
pub struct CenterState {
    /// Whether calls count as made on the main thread.
    pub is_main_thread: bool,
    /// Whether the program has a center.
    pub is_available: bool,
    /// The `UNAuthorizationStatus`.
    pub status: isize,
    /// The answer to a post.
    pub post_answer: PostAnswer,
    /// Who answers for the center.
    pub delegate: DelegateHolder,
    /// The question whose answers are held back until [`FakeCenter::release`].
    pub holds: Option<Asked>,
    held: Held,
    /// How many removals the system ignores before it carries one out.
    pub removals_ignored: usize,
    /// What is on screen, of every plugin and of the app.
    pub list: Vec<FakeNotice>,
    /// What is scheduled, of every plugin and of the app.
    pub scheduled: Vec<FakeNotice>,
    /// How long a notification takes to reach the screen, in milliseconds of the center's time. It
    /// is in neither list meanwhile.
    pub delivery_ms: u32,
    on_their_way: Vec<OnItsWay>,
    /// How long a notification on screen is missing from the list, in milliseconds of the center's
    /// time. A removal reaches it all the same.
    pub listing_ms: u32,
    unlisted: Vec<(String, Duration)>,
    /// How long a removal takes, in milliseconds of the center's time, which then also passes in a
    /// half's pauses. A later post of the same name is not affected.
    pub removal_ms: u32,
    removals: Vec<SlowRemoval>,
    /// Lets a scheduled notification that came due, or one removed on its way, land after a newer
    /// post of its name and replace it.
    pub lands_in_any_order: bool,
    /// Lets time pass in a half's pauses even without `removal_ms`.
    pub passes_time_in_pauses: bool,
    /// How long the system takes to answer a list or a status, in real time.
    pub answers_after: Option<Duration>,
    /// Whether the system gives background time, as an iPhone does.
    pub gives_background_time: bool,
    /// The background time that the system says is left, in milliseconds.
    pub background_left_ms: Option<u32>,
    /// Expires a background task while it is being given.
    pub expires_at_once: bool,
    /// How many questions came while no task was held.
    pub asked_before_a_task: usize,
    /// How many background tasks began.
    pub tasks_begun: usize,
    /// How many background tasks are held.
    pub tasks_held: usize,
    expiries: Vec<Work>,
    /// When it last took the time back. A task begun within [`SILENT_MS`] of that is given but
    /// never told of its end.
    expired_at: Option<Duration>,
    timers: Vec<(Duration, Work)>,
    /// Takes a post whose answer is held back only when the answer is given.
    pub takes_posts_late: bool,
    /// Whether the app is in front. The delegate then decides about each arrival, and one that it
    /// refuses is not listed.
    pub is_in_front: bool,
    /// Whether there is a settings page for the app's notifications.
    pub has_settings_page: bool,
    /// Whether the last question to the user included the sound.
    pub asked_for_sound: bool,
    /// The time that passed.
    passed: Duration,
    /// The time that the device slept, not part of `passed`.
    slept: Duration,
    /// How far the user set the clock back.
    set_back: Duration,
    /// What the half asked, in order.
    pub asked: Vec<Asked>,
    /// What it posted, in order.
    pub posted: Vec<Posted>,
    /// The details of each post, in the same order.
    pub details: Vec<PostedDetails>,
    /// The slots of each removal of both kinds, in order.
    pub removed: Vec<Vec<usize>>,
    /// The slots of each removal of what is on screen only.
    pub removed_shown: Vec<Vec<usize>>,
    /// The slots of each removal of what is scheduled only.
    pub removed_scheduled: Vec<Vec<usize>>,
}

/// The longest step of the center's time. Events within one step have no order.
const TIME_STEP_MS: u32 = 25;

/// How long after an expiry the system gives a background task without ever reporting its end (iOS
/// 26.5 simulator).
const SILENT_MS: u32 = 5_000;

/// The most scheduled notifications the system keeps for one app. One more silently replaces the
/// oldest (iOS 26.5 simulator).
pub const MAX_KEPT_SCHEDULED: usize = 64;

#[derive(Debug)]
struct OnItsWay {
    notice: FakeNotice,
    lands_at: Duration,
    /// It was removed on its way.
    is_overtaken: bool,
}

/// A removal that is not carried out yet.
#[derive(Debug)]
struct SlowRemoval {
    names: Vec<String>,
    scope: Scope,
    done_at: Duration,
}

struct Work(Box<dyn FnOnce() + Send>);

impl fmt::Debug for Work {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Work")
    }
}

impl CenterState {
    fn carry_out(&mut self, names: &[String], scope: Scope) {
        let is_kept = |notice: &FakeNotice| !names.contains(&notice.identifier);
        if scope != Scope::Scheduled {
            self.list.retain(is_kept);
            for on_its_way in &mut self.on_their_way {
                on_its_way.is_overtaken |= !is_kept(&on_its_way.notice);
            }
        }
        if scope != Scope::Shown {
            self.scheduled.retain(is_kept);
        }
    }

    fn carry_out_removals(&mut self, is_done: impl Fn(&SlowRemoval) -> bool) {
        let done: Vec<_> = self
            .removals
            .extract_if(.., |removal| is_done(removal))
            .collect();
        for removal in done {
            self.carry_out(&removal.names, removal.scope);
        }
    }

    fn listed(&self) -> impl Iterator<Item = &FakeNotice> {
        let is_listed = |notice: &&FakeNotice| {
            let mut unlisted = self.unlisted.iter();
            self.listing_ms == 0
                || !unlisted.any(|(name, until)| *name == notice.identifier && *until > self.passed)
        };
        self.list.iter().filter(is_listed)
    }
}

#[derive(Default)]
struct Held(Vec<Box<dyn FnOnce() + Send>>);

impl fmt::Debug for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} answers", self.0.len())
    }
}

struct Run {
    number: u64,
    owners: Arc<Owners>,
}

/// A fake notification center.
pub struct FakeCenter {
    run: Mutex<Run>,
    started: Instant,
    state: Mutex<CenterState>,
    changed: Condvar,
}

impl FakeCenter {
    /// A center of an app that may post.
    pub fn new() -> FakeCenter {
        FakeCenter::with(|_| {})
    }

    /// A new center, with `change` applied to its state.
    pub fn with(change: impl FnOnce(&mut CenterState)) -> FakeCenter {
        let mut state = CenterState {
            is_main_thread: false,
            is_available: true,
            status: 2,
            post_answer: PostAnswer::Posted,
            delegate: DelegateHolder::Nobody,
            holds: None,
            held: Held::default(),
            removals_ignored: 0,
            list: Vec::new(),
            scheduled: Vec::new(),
            delivery_ms: 0,
            on_their_way: Vec::new(),
            listing_ms: 0,
            unlisted: Vec::new(),
            removal_ms: 0,
            removals: Vec::new(),
            lands_in_any_order: false,
            passes_time_in_pauses: false,
            answers_after: None,
            gives_background_time: false,
            background_left_ms: None,
            expires_at_once: false,
            asked_before_a_task: 0,
            tasks_begun: 0,
            tasks_held: 0,
            expiries: Vec::new(),
            expired_at: None,
            timers: Vec::new(),
            takes_posts_late: false,
            is_in_front: false,
            has_settings_page: false,
            asked_for_sound: false,
            passed: Duration::ZERO,
            slept: Duration::ZERO,
            set_back: Duration::ZERO,
            asked: Vec::new(),
            posted: Vec::new(),
            details: Vec::new(),
            removed: Vec::new(),
            removed_shown: Vec::new(),
            removed_scheduled: Vec::new(),
        };
        change(&mut state);
        FakeCenter {
            run: Mutex::new(Run {
                number: 0,
                owners: Arc::new(Owners::new()),
            }),
            started: Instant::now(),
            state: Mutex::new(state),
            changed: Condvar::new(),
        }
    }

    /// Reads or changes the state.
    pub fn read<T>(&self, read: impl FnOnce(&mut CenterState) -> T) -> T {
        read(&mut lock(&self.state))
    }

    /// Restarts the app: halves made from now on belong to a new run, and the center has no
    /// delegate. The system keeps its notifications.
    pub fn restart(&self) {
        let mut run = lock(&self.run);
        let number = run.number + 1;
        *run = Run {
            number,
            owners: Arc::new(Owners::of_run(number)),
        };
        drop(run);
        let _of_the_dead = self.read(|state| {
            state.delegate = DelegateHolder::Nobody;
            state.tasks_held = 0;
            let expiries = std::mem::take(&mut state.expiries);
            (expiries, std::mem::take(&mut state.timers))
        });
    }

    fn owners(&self) -> Arc<Owners> {
        Arc::clone(&lock(&self.run).owners)
    }

    /// Moves the center's time forward, and does what comes due on the way.
    pub fn pass_time(&self, millis: u32) {
        let mut left = millis;
        while left > 0 {
            let step = left.min(TIME_STEP_MS);
            self.pass_step(step);
            left -= step;
        }
    }

    fn pass_step(&self, millis: u32) {
        self.read(|state| {
            state.passed += Duration::from_millis(millis.into());
            let passed = state.passed;
            state.carry_out_removals(|removal| removal.done_at <= passed);
        });
        let now = self.started + self.read(|state| state.passed);
        while let Some(at) = self.read(|state| {
            let mut scheduled = state.scheduled.iter();
            scheduled.position(|notice| notice.due.is_some_and(|due| due <= now))
        }) {
            self.come_due(at);
        }
        self.deliver(|notice, passed| notice.lands_at <= passed);
        let due: Vec<_> = self.read(|state| {
            let passed = state.passed;
            state
                .timers
                .extract_if(.., |(at, _)| *at <= passed)
                .collect()
        });
        for (_, work) in due {
            work.0();
        }
    }

    /// Takes the background time back. Returns how many tasks are still held, for which the system
    /// would kill the app.
    pub fn expire_background_time(&self) -> usize {
        let expiries = self.read(|state| {
            state.expired_at = Some(state.passed);
            std::mem::take(&mut state.expiries)
        });
        for expired in expiries {
            expired.0();
        }
        self.read(|state| state.tasks_held)
    }

    /// Brings the app back to the front.
    pub fn come_to_front(&self) {
        self.owners().background().came_to_front();
    }

    /// Sets the user's clock back by `millis`, less than a day. Delivery times do not change.
    pub fn set_clock_back(&self, millis: u32) {
        let set_back = Duration::from_millis(millis.into());
        self.read(|state| {
            state.set_back += set_back;
            for notice in &mut state.scheduled {
                notice.says_due = notice.says_due.map(|due| due + set_back);
            }
        });
    }

    /// Lets the device sleep for `millis`: the user's clock goes on, the half's clock stands still.
    /// What came due arrives when time next passes.
    pub fn sleep(&self, millis: u32) {
        let slept = Duration::from_millis(millis.into());
        self.read(|state| {
            state.slept += slept;
            for notice in &mut state.scheduled {
                for due in [&mut notice.due, &mut notice.says_due] {
                    *due = due.and_then(|due| due.checked_sub(slept)).or(*due);
                }
            }
        });
    }

    /// Delivers everything on its way, and carries out every pending removal.
    pub fn deliver_all(&self) {
        self.deliver(|_, _| true);
        self.read(|state| state.carry_out_removals(|_| true));
    }

    /// Makes the scheduled notification at index `at` come due.
    ///
    /// # Panics
    ///
    /// If there is none.
    pub fn come_due(&self, at: usize) {
        let notice = self.read(|state| state.scheduled.remove(at));
        self.send(notice);
    }

    /// Sets the user's clock ahead, so that the scheduled notification at index `at` seems to have
    /// been due `millis` ago. Its delivery does not change.
    ///
    /// # Panics
    ///
    /// If there is none.
    pub fn set_clock_ahead(&self, at: usize, millis: u32) {
        let seems = self.started + self.read(|state| state.passed);
        let seems = seems.checked_sub(Duration::from_millis(millis.into()));
        self.read(|state| state.scheduled[at].says_due = seems);
    }

    /// Puts `notice` on its way to the screen. Usually an earlier one of the same name lands first.
    /// With `lands_in_any_order`, a removed one can land later, and so can one that came due when
    /// `notice` is a post. Two that came due always keep their order.
    fn send(&self, notice: FakeNotice) {
        let keeps_order = !self.read(|state| state.lands_in_any_order);
        self.deliver(|ahead, _| {
            let came_due = ahead.notice.is_scheduled && !notice.is_scheduled;
            let can_be_later = ahead.is_overtaken || came_due;
            ahead.notice.is_named(&notice.identifier) && (keeps_order || !can_be_later)
        });
        let is_there = self.read(|state| {
            let delivery = Duration::from_millis(state.delivery_ms.into());
            state.on_their_way.push(OnItsWay {
                notice,
                lands_at: state.passed + delivery,
                is_overtaken: false,
            });
            delivery.is_zero()
        });
        if is_there {
            self.deliver(|notice, passed| notice.lands_at <= passed);
        }
    }

    fn deliver(&self, is_there: impl Fn(&OnItsWay, Duration) -> bool) {
        let (arrived, is_in_front) = self.read(|state| {
            let passed = state.passed;
            let on_their_way = &mut state.on_their_way;
            let arrived = on_their_way.extract_if(.., |notice| is_there(notice, passed));
            (arrived.collect::<Vec<_>>(), state.is_in_front)
        });
        for OnItsWay { notice, .. } in arrived {
            // The delegate is asked without the lock.
            if is_in_front && self.arrive(&notice) == Presentation::Nothing {
                continue;
            }
            self.read(|state| {
                let listed_at = state.passed + Duration::from_millis(state.listing_ms.into());
                state
                    .unlisted
                    .retain(|(name, _)| *name != notice.identifier);
                state.unlisted.push((notice.identifier.clone(), listed_at));
                replace(&mut state.list, notice);
            });
        }
    }

    /// Gives the answers that were held back.
    pub fn release(&self) {
        let held = self.read(|state| {
            state.holds = None;
            std::mem::take(&mut state.held)
        });
        for answer in held.0 {
            answer();
        }
    }

    /// Drops the held answers uncalled.
    pub fn drop_held(&self) {
        let held = self.read(|state| std::mem::take(&mut state.held));
        drop(held);
    }

    /// Waits until the state satisfies `is_so`.
    ///
    /// # Panics
    ///
    /// After 10 seconds.
    pub fn wait_until(&self, is_so: impl Fn(&CenterState) -> bool) {
        let state = lock(&self.state);
        let waited = self
            .changed
            .wait_timeout_while(state, LONG, |state| !is_so(state));
        let (_state, timeout) = waited.expect("the fake's lock");
        assert!(!timeout.timed_out(), "the half does it");
    }

    /// How the delegate shows `notice` while the app is in front. Nothing without this crate's
    /// delegate.
    pub fn arrive(&self, notice: &FakeNotice) -> Presentation {
        match self.holder() {
            DelegateHolder::Ours => self.owners().presentation_of(notice),
            _ => Presentation::Nothing,
        }
    }

    /// Taps `notice`.
    pub fn tap(&self, notice: &FakeNotice) {
        if self.holder() == DelegateHolder::Ours {
            self.owners().tapped(notice);
        }
    }

    fn answer(&self, asked: Asked, answer: impl FnOnce() + Send + 'static) {
        let mut state = lock(&self.state);
        state.asked.push(asked);
        state.asked_before_a_task += usize::from(state.tasks_held == 0);
        if state.holds == Some(asked) {
            state.held.0.push(Box::new(answer));
            drop(state);
            self.changed.notify_all();
            return;
        }
        let slow = [Asked::Status, Asked::List, Asked::ListScheduled].contains(&asked);
        let after = state.answers_after.filter(|_| slow);
        drop(state);
        self.changed.notify_all();
        if let Some(after) = after {
            std::thread::spawn(move || {
                std::thread::sleep(after);
                answer();
            });
            return;
        }
        answer();
    }
}

impl Default for FakeCenter {
    fn default() -> FakeCenter {
        FakeCenter::new()
    }
}

impl fmt::Debug for FakeCenter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeCenter")
            .field("state", &lock(&self.state))
            .finish_non_exhaustive()
    }
}

impl DelegatePlace for FakeCenter {
    fn holder(&self) -> DelegateHolder {
        self.read(|state| state.delegate)
    }

    fn set_ours(&self) {
        self.read(|state| state.delegate = DelegateHolder::Ours);
    }
}

fn replace(list: &mut Vec<FakeNotice>, notice: FakeNotice) {
    list.retain(|listed| !listed.is_named(&notice.identifier));
    list.push(notice);
}

/// A [`FakeCenter`] as used by one plugin in one run of the app.
struct PluginCenter {
    center: Arc<FakeCenter>,
    owners: Arc<Owners>,
    names: Names,
}

impl PluginCenter {
    fn answer_list(
        &self,
        asked: Asked,
        of: impl FnOnce(&CenterState) -> Vec<&FakeNotice>,
        done: Done<Vec<NoticeId>>,
    ) {
        let of_plugin = |notice: &FakeNotice| notice_id(&self.names, notice);
        let list = self
            .center
            .read(|state| of(state).into_iter().filter_map(of_plugin).collect());
        self.center.answer(asked, move || done(list));
    }
}

fn take(center: &FakeCenter, notice: FakeNotice) {
    // Removals asked for before a post of the same name are done when it is taken.
    center.read(|state| {
        state.carry_out_removals(|removal| removal.names.contains(&notice.identifier));
    });
    if notice.is_scheduled {
        center.read(|state| {
            replace(&mut state.scheduled, notice);
            if state.scheduled.len() > MAX_KEPT_SCHEDULED {
                state.scheduled.remove(0);
            }
        });
    } else {
        center.send(notice);
    }
}

impl Center for PluginCenter {
    fn owners(&self) -> &Owners {
        &self.owners
    }

    fn is_main_thread(&self) -> bool {
        self.center.read(|state| state.is_main_thread)
    }

    fn is_available(&self) -> bool {
        self.center.read(|state| state.is_available)
    }

    fn read_status(&self, done: Done<isize>) {
        let status = self.center.read(|state| state.status);
        self.center.answer(Asked::Status, move || done(status));
    }

    fn request_authorization(&self, with_sound: bool, done: Done<()>) {
        self.center.read(|state| state.asked_for_sound = with_sound);
        self.center.answer(Asked::Authorization, move || done(()));
    }

    fn install_delegate(&self, done: Done<bool>) {
        // While the answer is held back, the main thread has not got to it.
        let center = Arc::clone(&self.center);
        let claim = move || done(claim_delegate(&*center));
        self.center.answer(Asked::Delegate, claim);
    }

    fn post(&self, post: &Post<'_>, done: Done<PostAnswer>) {
        let mut notice = FakeNotice::posted(&self.names, post);
        let after = |after_ms: NonZeroU32| Duration::from_millis(after_ms.get().into());
        notice.due = post.after_ms.map(|after_ms| self.now() + after(after_ms));
        notice.says_due = notice.due;
        let (answer, is_taken_late) = self.center.read(|state| {
            state.posted.push(Posted {
                slot: post.id.slot,
                is_first: post.is_first,
                title: post.notice.title.to_owned(),
                body: post.notice.text.map(str::to_owned),
            });
            state.details.push(PostedDetails {
                after_ms: post.after_ms.map(NonZeroU32::get),
                raises_banner: post.raises_banner(),
                has_sound: post.has_sound(),
                thread: post.notice.thread.map(str::to_owned),
                place: post.notice.place,
            });
            let is_held = state.holds == Some(Asked::Post);
            (state.post_answer, is_held && state.takes_posts_late)
        });
        let center = Arc::clone(&self.center);
        let mut taken = (answer == PostAnswer::Posted).then_some(notice);
        if !is_taken_late && let Some(notice) = taken.take() {
            take(&center, notice);
        }
        self.center.answer(Asked::Post, move || {
            if let Some(notice) = taken {
                take(&center, notice);
            }
            done(answer);
        });
    }

    fn list(&self, done: Done<Vec<NoticeId>>) {
        self.answer_list(Asked::List, |state| state.listed().collect(), done);
    }

    fn list_scheduled(&self, done: Done<Vec<NoticeId>>) {
        self.answer_list(
            Asked::ListScheduled,
            |state| state.scheduled.iter().collect(),
            done,
        );
    }

    fn remove(&self, slots: &[usize], scope: Scope) {
        let names: Vec<_> = slots
            .iter()
            .filter_map(|slot| self.names.name(*slot))
            .collect();
        self.center.read(|state| {
            let removed = match scope {
                Scope::Both => &mut state.removed,
                Scope::Shown => &mut state.removed_shown,
                Scope::Scheduled => &mut state.removed_scheduled,
            };
            removed.push(slots.to_vec());
            if state.removals_ignored > 0 {
                state.removals_ignored -= 1;
                return;
            }
            if state.removal_ms == 0 {
                return state.carry_out(&names, scope);
            }
            let done_at = state.passed + Duration::from_millis(state.removal_ms.into());
            state.removals.push(SlowRemoval {
                names,
                scope,
                done_at,
            });
        });
        self.center.answer(Asked::Remove, || {});
    }

    fn open_settings(&self, done: Done<bool>) {
        let has_page = self.center.read(|state| state.has_settings_page);
        self.center.answer(Asked::Settings, move || done(has_page));
    }

    fn now(&self) -> Instant {
        self.center.started + self.center.read(|state| state.passed)
    }

    fn wall_now(&self) -> SystemTime {
        let day = Duration::from_secs(86_400);
        let shown = |state: &mut CenterState| day + state.passed + state.slept - state.set_back;
        UNIX_EPOCH + self.center.read(shown)
    }

    fn background_time_left_ms(&self) -> Option<u32> {
        self.center.read(|state| state.background_left_ms)
    }

    fn after(&self, millis: u32, work: Box<dyn FnOnce() + Send>) {
        self.center.read(|state| {
            let at = state.passed + Duration::from_millis(millis.into());
            state.timers.push((at, Work(work)));
        });
    }

    fn begin_background_task(&self, expired: Box<dyn FnOnce() + Send>) -> Option<EndTask> {
        let (is_given, is_over) = self.center.read(|state| {
            if state.gives_background_time {
                state.tasks_begun += 1;
                state.tasks_held += 1;
                let silent = Duration::from_millis(SILENT_MS.into());
                let is_told = state
                    .expired_at
                    .is_none_or(|at| state.passed >= at + silent);
                if is_told {
                    state.expiries.push(Work(expired));
                }
            }
            (state.gives_background_time, state.expires_at_once)
        });
        if is_over {
            self.center.expire_background_time();
        }
        let center = Arc::clone(&self.center);
        let end = move || center.read(|state| state.tasks_held -= 1);
        is_given.then(|| Box::new(end) as EndTask)
    }

    fn pause(&self, millis: u32) {
        let is_waited_for =
            |state: &mut CenterState| state.removal_ms > 0 || state.passes_time_in_pauses;
        if self.center.read(is_waited_for) {
            self.center.pass_time(millis);
        }
    }
}

/// A notification as the system hands it over. `Debug` prints the length of its title.
#[derive(Clone, PartialEq, Eq)]
pub struct FakeNotice {
    identifier: String,
    title: String,
    numbers: Vec<(String, u64)>,
    is_active: bool,
    is_scheduled: bool,
    /// When the system delivers it.
    due: Option<Instant>,
    /// When it is due by its own `userInfo`, read by the user's current clock.
    says_due: Option<Instant>,
}

impl FakeNotice {
    #[cfg(test)]
    pub(crate) fn of(names: &Names, id: NoticeId, raises_banner: bool) -> FakeNotice {
        let mut notice = crate::notices::Notice::new("");
        notice.is_quiet = !raises_banner;
        FakeNotice::posted(
            names,
            &Post {
                id,
                is_first: true,
                after_ms: None,
                notice: &notice,
            },
        )
    }

    fn posted(names: &Names, post: &Post<'_>) -> FakeNotice {
        let id = post.id;
        let place = post.notice.place;
        let numbers = [
            Some((names.run_key(), id.run)),
            Some((names.number_key(), id.number)),
            place.map(|place| (names.place_key(), place.into())),
        ];
        FakeNotice {
            identifier: names.name(id.slot).expect("a slot of the plugin's"),
            title: post.notice.title.to_owned(),
            numbers: numbers.into_iter().flatten().collect(),
            is_active: post.raises_banner(),
            is_scheduled: id.kind == Kind::Scheduled,
            due: None,
            says_due: None,
        }
    }

    /// One without a post's numbers, such as one of the app's own.
    pub fn named(identifier: &str) -> FakeNotice {
        FakeNotice {
            identifier: identifier.to_owned(),
            title: String::new(),
            numbers: Vec::new(),
            is_active: true,
            is_scheduled: false,
            due: None,
            says_due: None,
        }
    }

    /// Replaces the number under `key`. `None` stands for something that is no number.
    pub fn with_number(mut self, key: &str, number: Option<u64>) -> FakeNotice {
        self.numbers.retain(|(name, _)| name != key);
        let number = number.map(|number| (key.to_owned(), number));
        self.numbers.extend(number);
        self
    }

    /// Its identifier in the center.
    pub fn identifier(&self) -> &str {
        &self.identifier
    }

    /// Its title.
    pub fn title(&self) -> &str {
        &self.title
    }
}

impl fmt::Debug for FakeNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeNotice")
            .field("identifier", &self.identifier)
            .field("title_bytes", &self.title.len())
            .field("numbers", &self.numbers)
            .field("is_active", &self.is_active)
            .field("is_scheduled", &self.is_scheduled)
            .finish()
    }
}

impl Delivered for FakeNotice {
    fn is_named(&self, name: &str) -> bool {
        self.identifier == name
    }

    fn number(&self, key: &str) -> Option<u64> {
        let number = self.numbers.iter().find(|(name, _)| name == key);
        number.map(|(_, number)| *number)
    }

    fn is_active(&self) -> bool {
        self.is_active
    }

    fn is_scheduled(&self) -> bool {
        self.is_scheduled
    }

    fn due(&self, _key: &str) -> Option<Instant> {
        self.says_due
    }
}
