//! For the tests of the halves: a notification center with no system behind it. It answers at once,
//! inside the call, unless the test holds that answer back. No half uses it outside its tests.
//!
//! Its time stands still until [`FakeCenter::pass_time`] moves it: how long a post is on its way to
//! the screen, and how old a removal is, are measured in it. The bounds of a half's waits are real
//! time.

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

/// A hang guard only: every wait ends by the event it waits for.
pub(crate) const LONG: Duration = Duration::from_secs(10);

/// `Notices::new` on `center`, with no call that waits longer than `wait`, nor in it a first show
/// for the delegate. Several plugins may have theirs on one center.
///
/// # Errors
///
/// As `Notices::new`.
pub fn notices(
    center: &Arc<FakeCenter>,
    names: Names,
    owner: Arc<dyn NoticeOwner>,
    wait: Duration,
) -> Result<Notices, RegisterError> {
    Notices::on(center_of(center, names), names, owner, [wait, wait])
}

/// The center as the plugin of `names` has it.
pub(crate) fn center_of(center: &Arc<FakeCenter>, names: Names) -> Arc<dyn Center> {
    Arc::new(PluginCenter {
        center: Arc::clone(center),
        owners: center.owners(),
        names,
    })
}

/// Locks a test's mutex; a panic of another test thread does not hide this one's result.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a half asked its center.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// What the user allows.
    Status,
    /// The question to the user.
    Authorization,
    /// The delegate, when nobody has one.
    Delegate,
    /// A post.
    Post,
    /// The list.
    List,
    /// The list of those that wait for their time.
    ListScheduled,
    /// A removal.
    Remove,
    /// The page in the system's settings.
    Settings,
}

/// A notification as it was posted. `Debug` prints the lengths of its texts.
#[derive(Clone, PartialEq, Eq)]
pub struct Posted {
    /// The slot it was posted in.
    pub slot: usize,
    /// Whether it raises a banner.
    pub is_first: bool,
    /// Its title.
    pub title: String,
    /// Its text.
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

/// The rest of a post, which a [`Posted`] does not say.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PostedDetails {
    /// The time until it is delivered; `None` for at once.
    pub after_ms: Option<u32>,
    /// Whether it lights the screen and raises a banner.
    pub raises_banner: bool,
    /// Whether it plays the system's sound.
    pub has_sound: bool,
    /// The name of its group.
    pub thread: Option<String>,
    /// The number that comes back with a tap.
    pub place: Option<u32>,
}

/// What a [`FakeCenter`] says, and what it was asked.
#[derive(Debug)]
pub struct CenterState {
    /// Whether the half calls from the main thread.
    pub is_main_thread: bool,
    /// Whether the program has a center.
    pub is_available: bool,
    /// The `UNAuthorizationStatus`.
    pub status: isize,
    /// What becomes of a post.
    pub post_answer: PostAnswer,
    /// Who answers for the center.
    pub delegate: DelegateHolder,
    /// The one question whose answers are held back, and those answers.
    pub holds: Option<Asked>,
    held: Held,
    /// How many removals the system takes until it carries one out.
    pub removals_ignored: usize,
    /// What is on screen, of every plugin and of the app.
    pub list: Vec<FakeNotice>,
    /// What waits for its time, likewise.
    pub scheduled: Vec<FakeNotice>,
    /// How long a notification is on its way to the screen, in milliseconds of the center's time:
    /// a post, and a scheduled one from its time on. It is in neither list meanwhile.
    pub delivery_ms: u32,
    on_their_way: Vec<OnItsWay>,
    /// How long the system keeps a notification that is on screen out of its list, in milliseconds
    /// of the center's time; 0 lists everything. A removal reaches it all the same.
    pub listing_ms: u32,
    unlisted: Vec<(String, Duration)>,
    /// How long a removal takes to be carried out, in milliseconds of the center's time. The time
    /// that a half waits between two looks passes for it. A later post of a name comes after it.
    pub removal_ms: u32,
    removals: Vec<SlowRemoval>,
    /// What came due, and what was removed on its way to the screen, can land after a newer post of
    /// its name, and take its place.
    pub lands_in_any_order: bool,
    /// The time that a half waits between two looks passes, also with no `removal_ms`.
    pub passes_time_in_pauses: bool,
    /// How long the system takes for each answer to a list or a settings read, in real time.
    pub answers_after: Option<Duration>,
    /// Whether the system gives the app time in the background, as an iPhone does.
    pub gives_background_time: bool,
    /// How long the system says that it still lets the app run in the background, in milliseconds.
    pub background_left_ms: Option<u32>,
    /// The system takes that time back while it gives it.
    pub expires_at_once: bool,
    /// How many questions came while no task was held.
    pub asked_before_a_task: usize,
    /// How many background tasks began, and how many of them are held.
    pub tasks_begun: usize,
    /// See `tasks_begun`.
    pub tasks_held: usize,
    expiries: Vec<Work>,
    /// When it last took the time back. It gives a task that begins within [`SILENT_MS`] of that,
    /// and never says that its time is over.
    expired_at: Option<Duration>,
    timers: Vec<(Duration, Work)>,
    /// A post whose answer is held back is taken as the answer is given, and not before.
    pub takes_posts_late: bool,
    /// The app is in front: what arrives is shown as the center's delegate says, and is not in the
    /// list when that says nothing.
    pub is_in_front: bool,
    /// The system has a page for the app's notifications.
    pub has_settings_page: bool,
    /// Whether the last question to the user was for the sound too.
    pub asked_for_sound: bool,
    /// The time that passed.
    passed: Duration,
    /// The time that the device slept beside it.
    slept: Duration,
    /// How far the user set the clock back.
    set_back: Duration,
    /// What the half asked, in order.
    pub asked: Vec<Asked>,
    /// What it posted, in order.
    pub posted: Vec<Posted>,
    /// The rest of each, in the same order.
    pub details: Vec<PostedDetails>,
    /// The slots of each removal of both kinds, in order.
    pub removed: Vec<Vec<usize>>,
    /// Those of each removal of what is on screen alone.
    pub removed_shown: Vec<Vec<usize>>,
    /// Those of each removal of what is scheduled alone.
    pub removed_scheduled: Vec<Vec<usize>>,
}

/// The longest step in which the center's time moves: what is due within one is done in no order.
const TIME_STEP_MS: u32 = 25;

/// How long after the system took the app's time back a new background task gets no word of its end
/// (seen in the iOS 26.5 simulator).
const SILENT_MS: u32 = 5_000;

/// The most scheduled notifications that the system keeps of one app. One more takes the place of
/// the oldest, and nobody is told (seen in the iOS 26.5 simulator).
pub const MAX_KEPT_SCHEDULED: usize = 64;

/// A notification that is in neither list.
#[derive(Debug)]
struct OnItsWay {
    notice: FakeNotice,
    lands_at: Duration,
    /// It was removed on its way.
    is_overtaken: bool,
}

/// A removal that was asked for and is not carried out.
#[derive(Debug)]
struct SlowRemoval {
    names: Vec<String>,
    scope: Scope,
    done_at: Duration,
}

/// Something that the system runs later.
struct Work(Box<dyn FnOnce() + Send>);

impl fmt::Debug for Work {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Work")
    }
}

impl CenterState {
    /// Takes away what `scope` has of `names`.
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

    /// Carries out the removals that `is_done` says yes to.
    fn carry_out_removals(&mut self, is_done: impl Fn(&SlowRemoval) -> bool) {
        let done: Vec<_> = self
            .removals
            .extract_if(.., |removal| is_done(removal))
            .collect();
        for removal in done {
            self.carry_out(&removal.names, removal.scope);
        }
    }

    /// The notifications on screen that the system lists.
    fn listed(&self) -> impl Iterator<Item = &FakeNotice> {
        let is_listed = |notice: &&FakeNotice| {
            let mut unlisted = self.unlisted.iter();
            self.listing_ms == 0
                || !unlisted.any(|(name, until)| *name == notice.identifier && *until > self.passed)
        };
        self.list.iter().filter(is_listed)
    }
}

/// The answers that are held back.
#[derive(Default)]
struct Held(Vec<Box<dyn FnOnce() + Send>>);

impl fmt::Debug for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} answers", self.0.len())
    }
}

/// A run of the app: how many were before it, and its plugins.
struct Run {
    number: u64,
    owners: Arc<Owners>,
}

/// A notification center of a test's.
pub struct FakeCenter {
    /// Those of the app's run that is on.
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

    /// The same, with `change` made.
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

    /// What `read` makes of the state, which it may change.
    pub fn read<T>(&self, read: impl FnOnce(&mut CenterState) -> T) -> T {
        read(&mut lock(&self.state))
    }

    /// The app ended, and starts again: the halves that are made from now on are those of another
    /// run, and the center has no delegate. What the system has stays.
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

    /// The plugins of the run that is on.
    fn owners(&self) -> Arc<Owners> {
        Arc::clone(&lock(&self.run).owners)
    }

    /// Moves the center's time, and has the system do what is due by then, in its order.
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

    /// The system takes the app's time in the background back. How many tasks are held after that:
    /// it ends an app that still has one.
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

    /// The app comes back to the front.
    pub fn come_to_front(&self) {
        self.owners().background().came_to_front();
    }

    /// The user sets the clock back by `millis`, less than a day. The system's own timer does not
    /// mind.
    pub fn set_clock_back(&self, millis: u32) {
        let set_back = Duration::from_millis(millis.into());
        self.read(|state| {
            state.set_back += set_back;
            for notice in &mut state.scheduled {
                notice.says_due = notice.says_due.map(|due| due + set_back);
            }
        });
    }

    /// The device sleeps for `millis`: the user's clock goes on and the scheduled ones come closer,
    /// while the clock that the half counts with stands still. What came due meanwhile comes with
    /// the next time that passes.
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

    /// Delivers everything that is on its way, and carries out every removal that was asked for.
    pub fn deliver_all(&self) {
        self.deliver(|_, _| true);
        self.read(|state| state.carry_out_removals(|_| true));
    }

    /// The time of the scheduled notification `at` comes: it leaves the list of those that wait,
    /// and is on its way.
    ///
    /// # Panics
    ///
    /// When there is none.
    pub fn come_due(&self, at: usize) {
        let notice = self.read(|state| state.scheduled.remove(at));
        self.send(notice);
    }

    /// The user set the clock ahead: the scheduled notification `at` seems to have been due `millis`
    /// ago. The system's own timer does not mind.
    ///
    /// # Panics
    ///
    /// When there is none.
    pub fn set_clock_ahead(&self, at: usize, millis: u32) {
        let seems = self.started + self.read(|state| state.passed);
        let seems = seems.checked_sub(Duration::from_millis(millis.into()));
        self.read(|state| state.scheduled[at].says_due = seems);
    }

    /// Puts `notice` on its way to the screen. One of the same name that is ahead of it gets there
    /// first when the system keeps an order. When it keeps none, one that was removed can come later,
    /// and so can one that came due when `notice` is a post. Two that came due keep theirs: the
    /// newer one is due by its own delay after the older one.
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

    /// Brings those on screen that are on their way and that `is_there` says yes to, with the time
    /// that passed.
    fn deliver(&self, is_there: impl Fn(&OnItsWay, Duration) -> bool) {
        let (arrived, is_in_front) = self.read(|state| {
            let passed = state.passed;
            let on_their_way = &mut state.on_their_way;
            let arrived = on_their_way.extract_if(.., |notice| is_there(notice, passed));
            (arrived.collect::<Vec<_>>(), state.is_in_front)
        });
        for OnItsWay { notice, .. } in arrived {
            // The delegate is asked with no lock held.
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

    /// The system answers what it held back.
    pub fn release(&self) {
        let held = self.read(|state| {
            state.holds = None;
            std::mem::take(&mut state.held)
        });
        for answer in held.0 {
            answer();
        }
    }

    /// The system drops what it held back, unanswered.
    pub fn drop_held(&self) {
        let held = self.read(|state| std::mem::take(&mut state.held));
        drop(held);
    }

    /// Waits until the half did what `is_so` looks for.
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

    /// What the center's delegate has shown of `notice`, which arrives while the app is in front;
    /// nothing with no delegate of this crate's.
    pub fn arrive(&self, notice: &FakeNotice) -> Presentation {
        match self.holder() {
            DelegateHolder::Ours => self.owners().presentation_of(notice),
            _ => Presentation::Nothing,
        }
    }

    /// The user taps `notice`.
    pub fn tap(&self, notice: &FakeNotice) {
        if self.holder() == DelegateHolder::Ours {
            self.owners().tapped(notice);
        }
    }

    /// Records the question, and answers it now or, when it is held, at `release`.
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

/// Puts `notice` in the place of the one with its name.
fn replace(list: &mut Vec<FakeNotice>, notice: FakeNotice) {
    list.retain(|listed| !listed.is_named(&notice.identifier));
    list.push(notice);
}

/// A [`FakeCenter`] with the names of one plugin, as the real center is used by one in one run of
/// the app.
struct PluginCenter {
    center: Arc<FakeCenter>,
    owners: Arc<Owners>,
    names: Names,
}

impl PluginCenter {
    /// Hands `done` those of the plugin's that `of` has.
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

/// The system takes `notice`.
fn take(center: &FakeCenter, notice: FakeNotice) {
    // What was asked for before a post of its name is over when that is taken.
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

/// One of the app's notifications, as the system hands it over. `Debug` prints the length of its
/// title.
#[derive(Clone, PartialEq, Eq)]
pub struct FakeNotice {
    identifier: String,
    title: String,
    /// What it carries, by key.
    numbers: Vec<(String, u64)>,
    is_active: bool,
    is_scheduled: bool,
    /// When it is due.
    due: Option<Instant>,
    /// When it is due by its own word, read by the clock of today.
    says_due: Option<Instant>,
}

impl FakeNotice {
    /// The post `id` of a plugin with these names.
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

    /// One that carries no number of a post: one of the app's own, or one that an earlier run left.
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

    /// The same with `number` under `key`, in place of what it has there; `None` for something that
    /// is no number.
    pub fn with_number(mut self, key: &str, number: Option<u64>) -> FakeNotice {
        self.numbers.retain(|(name, _)| name != key);
        let number = number.map(|number| (key.to_owned(), number));
        self.numbers.extend(number);
        self
    }

    /// Its name in the center.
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
