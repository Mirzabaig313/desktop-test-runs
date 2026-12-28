//! A plugin's notifications: how long a call waits for the system, and when a notification is
//! certainly gone. The system is behind the [`Center`] trait, so this is tested on every host.
//!
//! The system removes a notification without an answer, and delivers a post some time after it took
//! it. A removal that finds nothing in the system's list therefore proves nothing about a post made
//! just before. [`Posts`] remembers the newest post of each slot. A removal answers
//! [`Removal::Done`] only if that post was seen in the list and is gone, or if a second removal at
//! least [`SECOND_REMOVAL_MS`] later finds nothing.
//!
//! A scheduled notification waits in a list of its own. When its time comes it leaves that list,
//! and is in neither until it is on screen, so it needs a second removal too. An earlier run may
//! have scheduled one, so at the start every slot counts as having one.

mod posts;
#[cfg(test)]
mod tests;

use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

pub(crate) use posts::Posts;
use posts::{Coming, Due, Looked, Turn};

use crate::background::{EndTask, Hold, Left};
use crate::names::Names;
use crate::owners::{NoticeOwner, Owners, Presentation, RegisterError, Registration};
use crate::wait::{Answer, Bound, Done, ask};

/// The longest a call waits for the system, in milliseconds, all its questions together. A show has
/// failed after that, but the system can still take the post, and `landed` runs then. See
/// [`MAX_DUE_SHOW_WAIT_MS`] for the exception.
pub const MAX_NOTICE_WAIT_MS: u32 = 2_000;

/// The longest a show waits, in milliseconds, when it first has to let a scheduled notification
/// arrive that was removed as it came due. Nothing is posted after that.
pub const MAX_DUE_SHOW_WAIT_MS: u32 = 2_500;

const DUE_SHOW_QUARTERS: u32 = 5;
const _: () = assert!(MAX_DUE_SHOW_WAIT_MS == MAX_NOTICE_WAIT_MS / 4 * DUE_SHOW_QUARTERS);

/// The longest to wait for the main thread to set the delegate, in milliseconds. After that the
/// notification is posted anyway, and does not show while the app is in front.
#[cfg(target_vendor = "apple")]
pub(crate) const MAX_DELEGATE_WAIT_MS: u32 = 500;

/// How long after a removal the second one is made, in milliseconds. It gives a post that the first
/// one overtook time to arrive. The half does the waiting.
pub const SECOND_REMOVAL_MS: u32 = 1_000;

/// How often a removal looks whether the notification is gone, in milliseconds.
pub(crate) const LOOK_MS: u32 = 20;

const NO_SUCH_SLOT: &str = "the plugin has no such slot";

const ON_MAIN: &str = "a call that waits for notification services runs off the main thread";

/// The system's answer to a post.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostAnswer {
    /// The system took it.
    Posted,
    /// The app may not post notifications.
    NotAllowed,
    /// The system refused it for another reason.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Delivered at once.
    Shown,
    /// Delivered at its time. It stays of this kind once it is on screen.
    Scheduled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    Both,
    /// What is on screen, including a scheduled notification whose time has come.
    Shown,
    Scheduled,
}

impl From<Kind> for Scope {
    fn from(kind: Kind) -> Scope {
        match kind {
            Kind::Shown => Scope::Shown,
            Kind::Scheduled => Scope::Scheduled,
        }
    }
}

impl Scope {
    fn kinds(self) -> &'static [Kind] {
        match self {
            Scope::Both => &[Kind::Shown, Kind::Scheduled],
            Scope::Shown => &[Kind::Shown],
            Scope::Scheduled => &[Kind::Scheduled],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoticeId {
    pub(crate) slot: usize,
    /// The run of the app that posted it, 0 if unknown.
    pub(crate) run: u64,
    pub(crate) number: u64,
    pub(crate) kind: Kind,
    /// When it is due, if it is still waiting and says so.
    pub(crate) due: Option<Instant>,
}

/// The content of a notification. `Debug` prints the lengths of its texts, not the texts.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Notice<'a> {
    /// The first line.
    pub title: &'a str,
    /// The text below the title.
    pub text: Option<&'a str>,
    /// Goes to the list only, without a banner or a sound, even at a first show. False by default.
    pub is_quiet: bool,
    /// Plays the system's sound with the banner, if the user allows it and the app is not in front.
    /// False by default. The user is asked for sound only if the owner's
    /// [`plays_sound`](crate::NoticeOwner::plays_sound) says so.
    pub has_sound: bool,
    /// The system groups the plugin's notifications that share this name. The system stores it, so
    /// never put the user's text here.
    pub thread: Option<&'a str>,
    /// A number that comes back with a tap ([`Tap::place`](crate::Tap::place)).
    pub place: Option<u32>,
}

impl<'a> Notice<'a> {
    /// A notification with a title only.
    pub const fn new(title: &'a str) -> Notice<'a> {
        Notice {
            title,
            text: None,
            is_quiet: false,
            has_sound: false,
            thread: None,
            place: None,
        }
    }
}

impl fmt::Debug for Notice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Notice")
            .field("title_bytes", &self.title.len())
            .field("text_bytes", &self.text.map(str::len))
            .field("is_quiet", &self.is_quiet)
            .field("has_sound", &self.has_sound)
            .field("thread_bytes", &self.thread.map(str::len))
            .field("place", &self.place)
            .finish()
    }
}

/// Whether the app may post notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Authorization {
    /// The user has not been asked.
    NotAsked,
    /// The app may not post, or the system gave a status that this crate does not know.
    Denied,
    /// The app may post. Includes provisional permission, whose notifications come quietly.
    Allowed,
}

/// The result of [`Notices::show`] or [`Notices::schedule`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShowAnswer {
    /// The system took the post.
    Shown,
    /// The app may not post notifications. Nothing was posted.
    NotificationsOff,
}

/// The result of a removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "a removal that was only asked for is made again a second later"]
#[non_exhaustive]
pub enum Removal {
    /// Nothing is on screen. After [`begin_scheduled_removal`](Notices::begin_scheduled_removal):
    /// nothing waits for its time.
    Done,
    /// Nothing is listed, but the system may still deliver an earlier post, or a scheduled one that
    /// has just come due. Remove once more [`SECOND_REMOVAL_MS`] later. A removal before that gives
    /// this answer again.
    Asked,
}

/// Why a call failed. It never contains the system's message, which could quote the app's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoticeError {
    /// This program has no notification center, for lack of a bundle identifier.
    NoCenter,
    /// The system did not answer in time.
    NoAnswer,
    /// The half has closed. Nothing was posted.
    Closing,
    /// The slot was removed while the show waited. Nothing was posted.
    Removed,
    /// The system refused the post or did not answer in time, or another post of the slot is under
    /// way. Also returned if the app may not post while the slot is owed a second removal. In each
    /// case, remove what the slot may hold.
    NotPosted,
    /// The notification is still on screen, or still waits for its time.
    NotRemoved,
}

impl fmt::Display for NoticeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NoticeError::NoCenter => "this program has no notification center",
            NoticeError::NoAnswer => "no answer from notification services",
            NoticeError::Closing => "the plugin's half closes",
            NoticeError::Removed => "the notification was removed before it was posted",
            NoticeError::NotPosted => "the notification was not posted",
            NoticeError::NotRemoved => "the notification was not removed",
        })
    }
}

impl std::error::Error for NoticeError {}

pub(crate) struct Post<'a> {
    pub(crate) id: NoticeId,
    /// Nothing of its slot was shown before.
    pub(crate) is_first: bool,
    /// The time until it is delivered, in milliseconds. `None` for at once.
    pub(crate) after_ms: Option<NonZeroU32>,
    pub(crate) notice: &'a Notice<'a>,
}

impl Post<'_> {
    /// Whether it raises a banner. Without one it only goes to the list and plays no sound.
    pub(crate) fn raises_banner(&self) -> bool {
        self.is_first && !self.notice.is_quiet
    }

    pub(crate) fn has_sound(&self) -> bool {
        self.raises_banner() && self.notice.has_sound
    }
}

/// The app's notification center. A `done` may be called late or never, on any thread.
pub(crate) trait Center: Send + Sync {
    fn owners(&self) -> &Owners;
    /// Whether this is the main thread, where no call may wait.
    fn is_main_thread(&self) -> bool;
    fn is_available(&self) -> bool;
    fn read_status(&self, done: Done<isize>);
    fn request_authorization(&self, with_sound: bool, done: Done<()>);
    /// Sets the center's delegate on the main thread if the app has none, and reports whether it is
    /// now this crate's.
    fn install_delegate(&self, done: Done<bool>);
    fn post(&self, post: &Post<'_>, done: Done<PostAnswer>);
    fn list(&self, done: Done<Vec<NoticeId>>);
    fn list_scheduled(&self, done: Done<Vec<NoticeId>>);
    fn remove(&self, slots: &[usize], scope: Scope);
    /// Opens the app's notification page in the system's settings, and reports whether there is
    /// one.
    fn open_settings(&self, done: Done<bool>);
    fn now(&self) -> Instant;
    /// The user's clock, which also runs while the device sleeps.
    fn wall_now(&self) -> SystemTime;
    /// Runs `work` once after `millis`, on a thread of the system's.
    fn after(&self, millis: u32, work: Box<dyn FnOnce() + Send>);
    /// Keeps the app awake after it left the screen, until the returned function is called. `None`
    /// if the system has no such thing. The system runs `expired` when it takes the time back, and
    /// the task has to end within that call. Any thread.
    fn begin_background_task(&self, expired: Box<dyn FnOnce() + Send>) -> Option<EndTask>;
    /// How long the app may still run in the background, in milliseconds. `None` if the system sets
    /// no limit. Any thread.
    fn background_time_left_ms(&self) -> Option<u32>;
    /// Blocks this thread, never the main one, for `millis`.
    fn pause(&self, millis: u32);
}

/// The notifications of one plugin's half, under the plugin's own [`Names`]. The center's delegate
/// asks the plugin's [`NoticeOwner`] about them.
///
/// A slot holds one notification on screen, which a new show replaces, and one scheduled
/// notification under the same name, which replaces the other when its time comes. All halves of a
/// plugin in the process share the slots.
///
/// A plugin that never schedules removes with [`begin_removal`](Notices::begin_removal). One that
/// does calls [`begin_scheduled_removal`](Notices::begin_scheduled_removal) and then
/// [`begin_shown_removal`](Notices::begin_shown_removal), so that the second call finds a
/// notification whose time comes between the two.
///
/// Calls may come from several threads, but not from the main one, since they wait for the system:
/// up to [`MAX_NOTICE_WAIT_MS`], or [`MAX_DUE_SHOW_WAIT_MS`] for some shows. Of two posts of one
/// slot at once, the second fails. A removal beside a show of its slot stops the show, or counts
/// its post as one that can still arrive.
///
/// On an iPhone the calls keep the app awake after it left the screen, until a post is answered and
/// a removal is certain. The system allows about 30 seconds.
///
/// When the half closes, call [`close`](Notices::close) before removing what it shows.
pub struct Notices {
    center: Arc<dyn Center>,
    names: Names,
    posts: Arc<Posts>,
    registration: Registration,
    is_closing: AtomicBool,
    wait: Duration,
    delegate_wait: Duration,
}

impl Notices {
    /// The notifications of `names` in this app's notification center. `owner` answers for them. It
    /// asks and posts nothing yet.
    ///
    /// If a plugin has several halves, the delegate asks the newest one that is not closed. The
    /// half may hold `owner` too, but `owner` must not keep the half alive.
    ///
    /// # Errors
    ///
    /// [`RegisterError::TooManyOwners`] if [`MAX_NOTICE_OWNERS`](crate::MAX_NOTICE_OWNERS) plugins
    /// are registered already.
    ///
    /// # Panics
    ///
    /// If the plugin already has a half with the same prefix and another number of names.
    #[cfg(target_vendor = "apple")]
    pub fn new(names: Names, owner: Arc<dyn NoticeOwner>) -> Result<Notices, RegisterError> {
        let center = Arc::new(crate::system::SystemCenter(names));
        let waits = [MAX_NOTICE_WAIT_MS, MAX_DELEGATE_WAIT_MS];
        let waits = waits.map(|wait_ms| Duration::from_millis(wait_ms.into()));
        Notices::on(center, names, owner, waits)
    }

    pub(crate) fn on(
        center: Arc<dyn Center>,
        names: Names,
        owner: Arc<dyn NoticeOwner>,
        [wait, delegate_wait]: [Duration; 2],
    ) -> Result<Notices, RegisterError> {
        let (posts, registration) = center.owners().register(names, owner)?;
        Ok(Notices {
            center,
            names,
            posts,
            registration,
            is_closing: AtomicBool::new(false),
            wait,
            delegate_wait,
        })
    }

    /// Closes the half: no show posts any more, not even one under way, and this half's owner hears
    /// of no tap. It does not block and removes nothing. Remove what the half shows after it. Any
    /// thread.
    pub fn close(&self) {
        self.is_closing.store(true, Ordering::SeqCst);
        self.center.owners().withdraw(&self.registration);
    }

    /// Whether the half has closed.
    pub fn is_closing(&self) -> bool {
        self.is_closing.load(Ordering::SeqCst)
    }

    /// A waiting call must not block the main thread, which the system needs to set the delegate
    /// and to deliver.
    fn assert_may_wait(&self) {
        assert!(!self.center.is_main_thread(), "{ON_MAIN}");
    }

    /// Whether this program has a notification center. Without a bundle identifier it has none. The
    /// answer never changes while the program runs.
    pub fn has_center(&self) -> bool {
        self.center.is_available()
    }

    /// Whether the app may post notifications now.
    ///
    /// # Errors
    ///
    /// If there is no notification center, or no answer in time.
    ///
    /// # Panics
    ///
    /// On the main thread.
    pub fn authorization(&self) -> Result<Authorization, NoticeError> {
        self.assert_may_wait();
        self.authorization_within(&Bound::of(self.wait))
    }

    fn authorization_within(&self, bound: &Bound) -> Result<Authorization, NoticeError> {
        if !self.center.is_available() {
            return Err(NoticeError::NoCenter);
        }
        let status = ask(|done| self.center.read_status(done)).wait(bound);
        status.map(authorization_of).ok_or(NoticeError::NoAnswer)
    }

    /// Asks the user for permission, then tells `on_answer` what
    /// [`authorization`](Notices::authorization) says. It does not block, and `on_answer` runs on
    /// any thread once the user has answered. If no answer comes, it is dropped or kept, uncalled.
    ///
    /// The system asks only once for the whole app, so the question includes the sound if any
    /// plugin [plays one](crate::NoticeOwner::plays_sound).
    pub fn request_authorization(&self, on_answer: Done<Result<Authorization, NoticeError>>) {
        if !self.center.is_available() {
            return on_answer(Err(NoticeError::NoCenter));
        }
        let center = Arc::clone(&self.center);
        let answered = move |()| {
            center.read_status(Box::new(move |status| {
                on_answer(Ok(authorization_of(status)));
            }));
        };
        let with_sound = self.center.owners().any_plays_sound();
        self.center
            .request_authorization(with_sound, Box::new(answered));
    }

    /// Sets this crate's delegate if the app has none, and tells `on_claim` whether it is in place.
    /// False means that the app has its own delegate, and no owner hears of a tap.
    ///
    /// On the main thread it is done when this returns, otherwise when the main thread gets to it.
    /// To hear of the tap that starts the app, call it on the main thread before the launch ends.
    pub fn claim_delegate(&self, on_claim: Done<bool>) {
        self.center.install_delegate(on_claim);
    }

    /// Whether owners hear of taps. False if the app has its own delegate, if there is no center,
    /// or if the main thread does not answer in time. Sets this crate's delegate if there is none.
    ///
    /// # Panics
    ///
    /// On the main thread.
    pub fn hears_taps(&self) -> bool {
        self.assert_may_wait();
        let bound = Bound::of(self.delegate_wait);
        let answer = ask(|done| self.center.install_delegate(done)).wait(&bound);
        answer.unwrap_or(false)
    }

    /// Opens the app's notification page in the system's settings. Returns whether there is one:
    /// only an iPhone has it, Mac Catalyst and the Mac do not.
    ///
    /// # Errors
    ///
    /// If there is no notification center, or no answer in time. The page can still open then.
    ///
    /// # Panics
    ///
    /// On the main thread.
    pub fn open_settings(&self) -> Result<bool, NoticeError> {
        self.assert_may_wait();
        if !self.center.is_available() {
            return Err(NoticeError::NoCenter);
        }
        let answer = ask(|done| self.center.open_settings(done));
        let opened = answer.wait(&Bound::of(self.wait));
        opened.ok_or(NoticeError::NoAnswer)
    }

    /// Posts `notice` in `slot`, replacing what the slot has on screen. With `is_first` it raises a
    /// banner. Without it the notification is replaced quietly.
    ///
    /// `landed` runs when the system takes the post, on a thread of the system's, even after this
    /// call gave up. If nobody wants the notification by then, start a removal on another thread,
    /// or it stays on screen. `landed` must not block.
    ///
    /// If a scheduled notification of `slot` was removed as it came due, this first waits for it to
    /// arrive, for at most a second after its time, so that the newer text wins.
    ///
    /// # Errors
    ///
    /// Nothing was posted, except with [`NoticeError::NotPosted`]: the system can then still take
    /// the post, and `landed` runs.
    ///
    /// # Panics
    ///
    /// If the plugin has no such slot, or on the main thread.
    pub fn show(
        &self,
        slot: usize,
        is_first: bool,
        notice: &Notice<'_>,
        landed: impl FnOnce() + Send + 'static,
    ) -> Result<ShowAnswer, NoticeError> {
        self.post(slot, is_first, None, notice, landed)
    }

    /// Has the system deliver `notice` after `after_ms`, with a banner, even if the app does not
    /// run then. It replaces what the slot has scheduled. What the slot has on screen stays until
    /// then.
    ///
    /// `landed` runs as in [`show`](Notices::show): when the system takes the request, which is
    /// before its time.
    ///
    /// # Errors
    ///
    /// Same as [`show`](Notices::show).
    ///
    /// # Panics
    ///
    /// Same as [`show`](Notices::show).
    pub fn schedule(
        &self,
        slot: usize,
        after_ms: NonZeroU32,
        notice: &Notice<'_>,
        landed: impl FnOnce() + Send + 'static,
    ) -> Result<ShowAnswer, NoticeError> {
        self.post(slot, true, Some(after_ms), notice, landed)
    }

    /// Whether a half may start a background task of its own. False for 10 seconds after the system
    /// took background time back: it kills an app that holds a task begun in that time. The calls
    /// here follow this rule themselves.
    pub fn may_hold_app(&self) -> bool {
        let background = self.center.owners().background();
        background.may_hold(self.center.now())
    }

    /// Tells the crate that the system took back the time of a half's own background task. Any
    /// thread.
    pub fn background_time_ended(&self) {
        let background = self.center.owners().background();
        background.rest_from(self.center.now());
    }

    fn post(
        &self,
        slot: usize,
        is_first: bool,
        after_ms: Option<NonZeroU32>,
        notice: &Notice<'_>,
        landed: impl FnOnce() + Send + 'static,
    ) -> Result<ShowAnswer, NoticeError> {
        assert!(slot < self.names.count(), "{NO_SUCH_SLOT}");
        self.assert_may_wait();
        let bound = Bound::of(self.wait);
        let kind = after_ms.map_or(Kind::Shown, |_| Kind::Scheduled);
        let slots = [slot];
        let mut hold = Hold::begin(&self.center, self.names, &slots, kind.into());
        hold.leaves(Left::AsBefore);
        let Some(turn) = self.posts.begin_turn(slot, kind) else {
            return Err(NoticeError::NotPosted);
        };
        // A half removes nothing after a refusal, so an ended notification that can still arrive
        // would stay.
        let refused = if turn.owes_second() {
            Err(NoticeError::NotPosted)
        } else {
            Ok(ShowAnswer::NotificationsOff)
        };
        let come = match kind {
            Kind::Shown => self.let_come(slot)?,
            Kind::Scheduled => None,
        };
        let has_waited = come.is_some();
        let (bound, late) = come.unwrap_or((bound, None));
        if self.authorization_within(&bound)? != Authorization::Allowed {
            return refused;
        }
        if is_first {
            self.wait_for_delegate(&bound);
        }
        // At the close a removal runs beside this post and finds nothing while the post waits. A
        // post made after it could outlive the process.
        if self.is_closing() {
            return Err(NoticeError::Closing);
        }
        // The caller is about to report a failure, so nothing is posted any more.
        if has_waited && bound.left().is_zero() {
            return Err(NoticeError::NoAnswer);
        }
        let now = Due {
            awake: self.center.now(),
            wall: self.center.wall_now(),
        };
        if kind == Kind::Scheduled {
            self.posts.note_replaced(slot, now);
        }
        let id = turn.begin().ok_or(NoticeError::Removed)?;
        if let Some(after_ms) = after_ms {
            let after = Duration::from_millis(after_ms.get().into());
            self.posts.is_due_at(slot, now.after(after));
        }
        let post = Post {
            id,
            is_first,
            after_ms,
            notice,
        };
        match self.hand_over(&post, landed).wait(&bound) {
            Some(PostAnswer::Posted) => {
                hold.leaves(Left::Nothing);
                if let Some(late) = late {
                    self.keep_on_top(&turn, &post, late, &bound);
                }
                Ok(ShowAnswer::Shown)
            }
            Some(PostAnswer::NotAllowed) => {
                turn.take_back(id);
                refused
            }
            Some(PostAnswer::Failed) | None => Err(NoticeError::NotPosted),
        }
    }

    /// Sets the center's delegate if there is none. The notification is posted even if that fails.
    fn wait_for_delegate(&self, bound: &Bound) {
        let wait = Bound::of(self.delegate_wait.min(bound.left()));
        let _ = ask(|done| self.center.install_delegate(done)).wait(&wait);
    }

    /// Gives `post` to the system. When the system takes it, `landed` runs. If the post was removed
    /// meanwhile, it is removed again.
    fn hand_over(
        &self,
        post: &Post<'_>,
        landed: impl FnOnce() + Send + 'static,
    ) -> Answer<PostAnswer> {
        let (posts, center, id) = (Arc::clone(&self.posts), Arc::clone(&self.center), post.id);
        ask(|done| {
            let done = move |answer| {
                if answer == PostAnswer::Posted {
                    posts.post_landed(id.slot, id.kind);
                    remove_if_over(&center, &posts, id);
                    landed();
                }
                done(answer);
            };
            self.center.post(post, Box::new(done));
        })
    }

    /// Waits for a scheduled notification of `slot` that was removed as it came due, so that the
    /// system sees the coming show as the newer one. It ends when that one is on screen or was
    /// refused by the delegate, and at most a second after its time.
    ///
    /// `None` when there is none to wait for. Otherwise the longer time limit of the whole show,
    /// and the notification if it has not come and still can.
    ///
    /// # Errors
    ///
    /// The half has closed, or the system did not answer in time.
    fn let_come(&self, slot: usize) -> Result<Option<(Bound, Option<Coming>)>, NoticeError> {
        let Some(mut coming) = self.posts.coming(slot) else {
            return Ok(None);
        };
        if self.center.now() >= coming.until {
            // It came long ago, and is replaced like any other.
            self.posts.has_come(slot);
            return Ok(None);
        }
        let bound = Bound::of(self.wait / 4 * DUE_SHOW_QUARTERS);
        loop {
            if self.is_closing() {
                return Err(NoticeError::Closing);
            }
            let listed = self.look(Scope::Shown).wait(&bound);
            let listed = listed.ok_or(NoticeError::NoAnswer)?;
            if listed.iter().any(|id| coming.is(id)) {
                break;
            }
            if self.center.now() >= coming.until {
                self.posts.has_come(slot);
                return Ok(Some((bound, Some(coming))));
            }
            self.center.pause(LOOK_MS);
            match self.posts.coming(slot) {
                Some(still) => coming = still,
                None => break,
            }
        }
        self.posts.has_come(slot);
        Ok(Some((bound, None)))
    }

    /// Waits until the system lists `post`, for at most a second and within `bound`. If `late`
    /// arrived in its place after all, posts once more.
    fn keep_on_top(&self, turn: &Turn<'_>, post: &Post<'_>, late: Coming, bound: &Bound) {
        let until = self.center.now() + Duration::from_millis(SECOND_REMOVAL_MS.into());
        while self.center.now() < until && !self.is_closing() {
            let Some(listed) = self.look(Scope::Shown).wait(bound) else {
                return;
            };
            let is_own = |id: &&NoticeId| (id.run, id.number) == (self.posts.run(), post.id.number);
            if listed.iter().any(|id| is_own(&id)) || bound.left().is_zero() {
                return;
            }
            if listed.iter().any(|id| late.is(id)) {
                // `None` if it was removed meanwhile.
                let Some(id) = turn.begin() else { return };
                let again = Post {
                    id,
                    is_first: false,
                    ..*post
                };
                // Quietly: the first post had its banner and its sound.
                let _is_taken = self.hand_over(&again, || {}).wait(bound);
                return;
            }
            self.center.pause(LOOK_MS);
        }
    }

    /// Asks for the removal of everything in `slots`, including what an earlier run of the app
    /// left, and does not block. The delegate shows no earlier post of these slots from now on. For
    /// a plugin that schedules nothing.
    ///
    /// # Panics
    ///
    /// If the plugin has no such slot.
    pub fn begin_removal<'a>(&'a self, slots: &'a [usize]) -> PendingRemoval<'a> {
        self.begin_removal_in(slots, Scope::Both)
    }

    /// Asks for the removal of what `slots` have on screen, including what an earlier run of the
    /// app left, and does not block. What they have scheduled stays. The delegate shows no earlier
    /// show of these slots from now on.
    ///
    /// # Panics
    ///
    /// If the plugin has no such slot.
    pub fn begin_shown_removal<'a>(&'a self, slots: &'a [usize]) -> PendingRemoval<'a> {
        self.begin_removal_in(slots, Scope::Shown)
    }

    /// Asks for the removal of what `slots` have scheduled, including by an earlier run of the app,
    /// and does not block. What they have on screen stays. The delegate shows nothing scheduled
    /// earlier from now on, even if it has just come due.
    ///
    /// # Panics
    ///
    /// If the plugin has no such slot.
    pub fn begin_scheduled_removal<'a>(&'a self, slots: &'a [usize]) -> PendingRemoval<'a> {
        self.begin_removal_in(slots, Scope::Scheduled)
    }

    fn begin_removal_in<'a>(&'a self, slots: &'a [usize], scope: Scope) -> PendingRemoval<'a> {
        let has_all = slots.iter().all(|slot| *slot < self.names.count());
        assert!(has_all, "{NO_SUCH_SLOT}");
        self.posts.end_in(slots, scope);
        let began = self.center.now();
        let before = self.center.is_available().then(|| {
            // Begun first: on a busy iPhone the calls below can outlast the previous task.
            let hold = Hold::begin(&self.center, self.names, slots, scope);
            // Asked before the removal, read later. The removal does not wait for it.
            let before = self.look(scope);
            self.center.remove(slots, scope);
            (before, hold)
        });
        PendingRemoval {
            notices: self,
            slots,
            scope,
            began,
            bound: Bound::of(self.wait),
            before,
        }
    }

    fn look(&self, scope: Scope) -> Answer<Vec<NoticeId>> {
        ask(|done| match scope {
            Scope::Both | Scope::Shown => self.center.list(done),
            Scope::Scheduled => self.center.list_scheduled(done),
        })
    }
}

impl fmt::Debug for Notices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Notices")
            .field("names", &self.names)
            .finish_non_exhaustive()
    }
}

/// A removal that was asked for. [`finish`](PendingRemoval::finish) reports the result.
#[must_use = "only `finish` tells whether the notifications are gone"]
pub struct PendingRemoval<'a> {
    notices: &'a Notices,
    slots: &'a [usize],
    scope: Scope,
    began: Instant,
    bound: Bound,
    /// What the system listed before the removal, and the background task. `None` without a center.
    before: Option<(Answer<Vec<NoticeId>>, Hold<'a>)>,
}

impl PendingRemoval<'_> {
    /// Waits until the system lists none of the notifications.
    ///
    /// # Errors
    ///
    /// If one is still listed at the end of the wait, or the system did not answer. Remove again.
    ///
    /// # Panics
    ///
    /// On the main thread.
    pub fn finish(self) -> Result<Removal, NoticeError> {
        self.notices.assert_may_wait();
        let Some((before, mut hold)) = self.before else {
            return Ok(Removal::Done);
        };
        let (notices, slots) = (self.notices, self.slots);
        let mut seen = before.wait(&self.bound).ok_or(NoticeError::NoAnswer)?;
        loop {
            let listed = notices.look(self.scope).wait(&self.bound);
            let mut listed = listed.ok_or(NoticeError::NoAnswer)?;
            listed.retain(|id| slots.contains(&id.slot));
            if listed.is_empty() {
                let looked = Looked {
                    seen: &seen,
                    began: self.began,
                    ended: notices.center.now(),
                    ended_wall: notices.center.wall_now(),
                };
                let removal = notices.posts.settle(slots, self.scope, &looked);
                if removal == Removal::Done {
                    hold.leaves(Left::Nothing);
                }
                return Ok(removal);
            }
            seen.append(&mut listed);
            if self.bound.left().is_zero() {
                return Err(NoticeError::NotRemoved);
            }
            notices.center.remove(slots, self.scope);
            notices.center.pause(LOOK_MS);
        }
    }
}

impl fmt::Debug for PendingRemoval<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingRemoval")
            .field("slots", &self.slots)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

/// Removes the post `id`, which the system has just taken, if it was removed before that: now, and
/// once more after it had time to arrive. The half that posted it may be closed already, so this
/// cannot be left to it.
fn remove_if_over(center: &Arc<dyn Center>, posts: &Arc<Posts>, id: NoticeId) {
    if !posts.is_newest_over(id) {
        return;
    }
    center.remove(&[id.slot], id.kind.into());
    let (for_second, posts) = (Arc::clone(center), Arc::clone(posts));
    let second = move || {
        if posts.is_newest_over(id) {
            for_second.remove(&[id.slot], id.kind.into());
        }
    };
    center.after(SECOND_REMOVAL_MS, Box::new(second));
}

/// Authorized, provisional and ephemeral (an app clip) may post (`UNNotificationSettings.h:12-27`).
fn authorization_of(status: isize) -> Authorization {
    match status {
        0 => Authorization::NotAsked,
        2..=4 => Authorization::Allowed,
        _ => Authorization::Denied,
    }
}

pub(crate) fn presentation(
    posts: &Posts,
    notice: Option<NoticeId>,
    shown: Presentation,
) -> Presentation {
    match notice {
        Some(id) if !posts.is_over(id) => shown,
        _ => Presentation::Nothing,
    }
}
