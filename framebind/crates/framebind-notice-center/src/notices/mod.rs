//! A plugin's notifications: how long a call waits for the system, and when a notification is gone
//! for certain. It knows the system's calls only as a [`Center`], so every host tests it.
//!
//! **Gone for certain.** The system removes a notification with no answer, and delivers a posted
//! one some time after it took the post: with the app in front, once the center's delegate said so
//! on the main thread. So a removal that finds nothing in the system's list proves nothing about a
//! post made just before. [`Posts`] remembers what each slot's newest post was, and the removal
//! answers [`Removal::Done`] only when that post was seen in the list and is gone from it, or when
//! a second removal, [`SECOND_REMOVAL_MS`] or more later, finds nothing. The delegate, which the
//! same [`Posts`] tells what was removed, shows nothing of it.
//!
//! **A scheduled one** waits in a list of its own. When its time comes it leaves that list, and is
//! in neither until it is on screen. So a removal that finds it in no list proves nothing about it
//! either. [`Posts`] remembers when the first list was last known to be without it, and what the
//! slot shows counts as gone only when a removal [`SECOND_REMOVAL_MS`] or more after that finds
//! nothing on screen. At the start of a run every slot counts as one with a scheduled one, since an
//! earlier run can have left it.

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

/// The longest one call waits for notification services, in milliseconds, all its questions
/// together. A show past it has failed, and its `landed` runs if the system takes the post after
/// all. A show that has to let a scheduled one come first has [`MAX_DUE_SHOW_WAIT_MS`].
pub const MAX_NOTICE_WAIT_MS: u32 = 2_000;

/// The longest a show waits, in milliseconds, all its questions together, when something scheduled
/// in its slot was removed as it came due and is let come first. Past it nothing is handed over.
pub const MAX_DUE_SHOW_WAIT_MS: u32 = 2_500;

/// The same in quarters of what another call waits.
const DUE_SHOW_QUARTERS: u32 = 5;
const _: () = assert!(MAX_DUE_SHOW_WAIT_MS == MAX_NOTICE_WAIT_MS / 4 * DUE_SHOW_QUARTERS);

/// The longest a first show, and a question about the center's delegate, waits for the main thread,
/// in milliseconds. Past it the notification is posted all the same, and does not show if the app
/// is in front and stays there.
#[cfg(target_vendor = "apple")]
pub(crate) const MAX_DELEGATE_WAIT_MS: u32 = 500;

/// How long after a removal the second one is made, in milliseconds: the time a post that the first
/// one overtook has to arrive. The half waits for it; nothing here does.
pub const SECOND_REMOVAL_MS: u32 = 1_000;

/// The time between two looks at the list for a notification that was told to go, in milliseconds.
pub(crate) const LOOK_MS: u32 = 20;

/// The panic for a slot that the plugin has no name for.
const NO_SUCH_SLOT: &str = "the plugin has no such slot";

/// The panic for a call that waits, made on the main thread.
const ON_MAIN: &str = "a call that waits for notification services runs off the main thread";

/// What became of a post.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostAnswer {
    /// The system took it.
    Posted,
    /// The app may not post notifications.
    NotAllowed,
    /// It refused the post for another reason.
    Failed,
}

/// Which of the two notifications of a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// One that is delivered at once.
    Shown,
    /// One that is delivered at its time. It stays of this kind once it is on screen.
    Scheduled,
}

/// What of its slots a removal takes away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// What is on screen, and what waits to be delivered.
    Both,
    /// What is on screen, a scheduled one whose time came among it.
    Shown,
    /// What waits for its time.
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
    /// Whose posts are over with the removal. One that is scheduled still comes after a removal of
    /// what is shown.
    fn kinds(self) -> &'static [Kind] {
        match self {
            Scope::Both => &[Kind::Shown, Kind::Scheduled],
            Scope::Shown => &[Kind::Shown],
            Scope::Scheduled => &[Kind::Scheduled],
        }
    }
}

/// A notification of a plugin's: its slot, and the number of its post in its run of the app. None
/// is a text of the app's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoticeId {
    pub(crate) slot: usize,
    /// The run of the app that posted it; 0 for none that says.
    pub(crate) run: u64,
    pub(crate) number: u64,
    pub(crate) kind: Kind,
    /// When one that waits for its time is due, as far as it says; `None` for any other.
    pub(crate) due: Option<Instant>,
}

/// What a notification shows. `Debug` prints the lengths of its texts.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct Notice<'a> {
    /// Its first line.
    pub title: &'a str,
    /// What stands below the title.
    pub text: Option<&'a str>,
    /// It goes to the list alone, with no banner and no sound, also at a first show. False as a
    /// rule.
    pub is_quiet: bool,
    /// The system's sound comes with its banner, where the user allows it. The center's delegate
    /// asks for none, so it plays only while the app is not in front. False as a rule. The owner's
    /// [`plays_sound`](crate::NoticeOwner::plays_sound) has the user asked for it.
    pub has_sound: bool,
    /// The system groups the plugin's notifications of one such name. It goes to the system, so it
    /// is of the plugin's or the app's code and never the user's.
    pub thread: Option<&'a str>,
    /// A number that comes back with a tap ([`Tap::place`](crate::Tap::place)).
    pub place: Option<u32>,
}

impl<'a> Notice<'a> {
    /// A notification with a title alone.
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

/// What the user allows the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Authorization {
    /// The user was not asked.
    NotAsked,
    /// The app may not post, or the system says something that this crate does not know.
    Denied,
    /// The app may post; a provisional permission, whose notifications come quietly, counts too.
    Allowed,
}

/// What became of a [`Notices::show`] or a [`Notices::schedule`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShowAnswer {
    /// The system took the post.
    Shown,
    /// The app may not post notifications, and nothing was posted.
    NotificationsOff,
}

/// What a removal did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "a removal that was only asked for is made again a second later"]
#[non_exhaustive]
pub enum Removal {
    /// None of it is on screen, or, after
    /// [`begin_scheduled_removal`](Notices::begin_scheduled_removal), none of it waits for its
    /// time.
    Done,
    /// The system lists none of it, and may still deliver a post that was made earlier. The half
    /// removes it once more, [`SECOND_REMOVAL_MS`] after this one; a removal that comes sooner is
    /// answered with this again. After [`begin_shown_removal`](Notices::begin_shown_removal) it
    /// also stands for a scheduled one whose time can have come just before it was removed.
    Asked,
}

/// Why a call failed. It holds no message of the system's, which could quote what the app posted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoticeError {
    /// This program has no notification center, for lack of a bundle identifier.
    NoCenter,
    /// Notification services did not answer in time.
    NoAnswer,
    /// The half closes: nothing was posted.
    Closing,
    /// The slot was removed while the show waited: nothing was posted.
    Removed,
    /// The system refused the post, or did not answer in time, or another post of the slot is under
    /// way. Or the app may not post, and an ended notification of the slot is owed its second
    /// removal. In each case the half removes what the slot may hold.
    NotPosted,
    /// The notification is on screen still, or waits for its time still.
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

/// A notification to post.
pub(crate) struct Post<'a> {
    pub(crate) id: NoticeId,
    /// Whether nothing of its slot was shown before.
    pub(crate) is_first: bool,
    /// The time until it is delivered, in milliseconds; `None` for at once.
    pub(crate) after_ms: Option<NonZeroU32>,
    pub(crate) notice: &'a Notice<'a>,
}

impl Post<'_> {
    /// Whether it raises a banner. One that does not is in the list, and neither lights the screen
    /// nor plays a sound.
    pub(crate) fn raises_banner(&self) -> bool {
        self.is_first && !self.notice.is_quiet
    }

    pub(crate) fn has_sound(&self) -> bool {
        self.raises_banner() && self.notice.has_sound
    }
}

/// The app's notification center. Each `done` may be called late or never, on any thread; no method
/// waits for it.
pub(crate) trait Center: Send + Sync {
    /// The plugins that post on this center, which its delegate asks.
    fn owners(&self) -> &Owners;
    /// Whether this is the main thread, which no call that waits may hold.
    fn is_main_thread(&self) -> bool;
    /// Whether this program can have a center. The other methods do nothing without one.
    fn is_available(&self) -> bool;
    /// `UNAuthorizationStatus` as it is now.
    fn read_status(&self, done: Done<isize>);
    /// Asks the user, if they were not asked before, and for the sound too `with_sound`.
    fn request_authorization(&self, with_sound: bool, done: Done<()>);
    /// Sets the center's delegate, on the main thread, if the app has none, and says whether it is
    /// this crate's now.
    fn install_delegate(&self, done: Done<bool>);
    /// Posts `post` in place of its slot's of the same kind.
    fn post(&self, post: &Post<'_>, done: Done<PostAnswer>);
    /// The plugin's notifications in the system's list of those that are on screen.
    fn list(&self, done: Done<Vec<NoticeId>>);
    /// The same of those that wait for their time.
    fn list_scheduled(&self, done: Done<Vec<NoticeId>>);
    fn remove(&self, slots: &[usize], scope: Scope);
    /// Opens the page for the app's notifications in the system's settings, and says whether there
    /// is one.
    fn open_settings(&self, done: Done<bool>);
    /// The time, which a test's center moves.
    fn now(&self) -> Instant;
    /// The same by the clock that the user sets, which goes on while the device sleeps.
    fn wall_now(&self) -> SystemTime;
    /// Runs `work` once, `millis` from now, on a thread of the system's.
    fn after(&self, millis: u32, work: Box<dyn FnOnce() + Send>);
    /// Has the system keep the app awake once it left the screen, until what this returns is
    /// called. `None` where it has no such thing. The system runs `expired` when it takes the time
    /// back, which ends the task in that call. Any thread.
    fn begin_background_task(&self, expired: Box<dyn FnOnce() + Send>) -> Option<EndTask>;
    /// How long the system still lets the app run once it left the screen, in milliseconds; `None`
    /// for a system that sets no such limit. Any thread.
    fn background_time_left_ms(&self) -> Option<u32>;
    /// Holds this thread, which is never the main one, for `millis`.
    fn pause(&self, millis: u32);
}

/// The notifications of one plugin's half in the app's notification center. It posts and removes
/// only under the plugin's own [`Names`], and the center's delegate asks the plugin's
/// [`NoticeOwner`] about them.
///
/// A slot holds one notification on screen: a show replaces the one before it. It holds one more
/// that is scheduled, beside it and under the same name, until its time comes and it takes the
/// place of the other. Every half of a plugin in the process shares the plugin's slots.
///
/// **Two ways to remove.** A plugin that schedules nothing removes with
/// [`begin_removal`](Notices::begin_removal). One that does uses
/// [`begin_scheduled_removal`](Notices::begin_scheduled_removal) and then
/// [`begin_shown_removal`](Notices::begin_shown_removal), in this order, so that a scheduled one
/// whose time comes between the two is found by the second.
///
/// Calls may come from several threads, but not from the main one: a call waits for the system up
/// to [`MAX_NOTICE_WAIT_MS`], a show at the due time of what it replaces up to
/// [`MAX_DUE_SHOW_WAIT_MS`], and a first show waits for the main thread. Of two posts of one slot
/// at once, the second fails. A removal beside a show of its slot stops the show, or counts its
/// post as one that can still arrive.
///
/// **On an iPhone** the calls keep the app awake once it left the screen, with one background task
/// for the whole app: a post until it is answered, and a removal until it is proved, the second one
/// that [`Removal::Asked`] asks for included. The system gives it about 30 seconds.
///
/// **What a half does for its promise.** The system can take a post after [`show`](Notices::show)
/// gave up on it, and tells `landed` alone. A notification that nobody wants by then stays on
/// screen unless `landed` has it removed; the crate's example does. And as the half closes it calls
/// [`close`](Notices::close), before it removes what it shows.
pub struct Notices {
    center: Arc<dyn Center>,
    names: Names,
    posts: Arc<Posts>,
    /// Has the half's owner answer, until it closes.
    registration: Registration,
    is_closing: AtomicBool,
    wait: Duration,
    delegate_wait: Duration,
}

impl Notices {
    /// The notifications of `names` in this app's notification center, with `owner` to answer for
    /// them. It asks and posts nothing.
    ///
    /// The center's delegate asks the newest half of the plugin that is not closed. The half may
    /// hold `owner` too; `owner` holds nothing that keeps the half alive.
    ///
    /// # Errors
    ///
    /// [`RegisterError::TooManyOwners`] for the plugin past
    /// [`MAX_NOTICE_OWNERS`](crate::MAX_NOTICE_OWNERS).
    ///
    /// # Panics
    ///
    /// When the plugin has a half with another number of names under the same prefix.
    #[cfg(target_vendor = "apple")]
    pub fn new(names: Names, owner: Arc<dyn NoticeOwner>) -> Result<Notices, RegisterError> {
        let center = Arc::new(crate::system::SystemCenter(names));
        let waits = [MAX_NOTICE_WAIT_MS, MAX_DELEGATE_WAIT_MS];
        let waits = waits.map(|wait_ms| Duration::from_millis(wait_ms.into()));
        Notices::on(center, names, owner, waits)
    }

    /// The same on `center`, with these waits: a call's, and in it the one for the delegate.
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

    /// The half closes: from here on a show posts nothing, also one that is under way and has not
    /// posted yet, and no tap is told to this half's owner. It waits for nothing and removes
    /// nothing: the half removes what it shows after it, with the calls as before. Any thread.
    pub fn close(&self) {
        self.is_closing.store(true, Ordering::SeqCst);
        self.center.owners().withdraw(&self.registration);
    }

    /// Whether the half closed.
    pub fn is_closing(&self) -> bool {
        self.is_closing.load(Ordering::SeqCst)
    }

    /// A call that waits holds up the main thread, which a first show and the delivery of a post
    /// wait for in turn.
    fn assert_may_wait(&self) {
        assert!(!self.center.is_main_thread(), "{ON_MAIN}");
    }

    /// Whether this program has a notification center. One with no bundle identifier has none, and
    /// that never changes while it runs.
    pub fn has_center(&self) -> bool {
        self.center.is_available()
    }

    /// Whether the app may post notifications now.
    ///
    /// # Errors
    ///
    /// There is no notification center, or no answer in time.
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

    /// Asks the user, for the sound too when a plugin of the app
    /// [plays one](crate::NoticeOwner::plays_sound): the system asks once for the whole app. Then
    /// it tells `on_answer` what [`authorization`](Notices::authorization) says. It waits for
    /// nothing: the answer is the user's, and comes when they give it, on any thread. One that
    /// never comes drops `on_answer` uncalled, or keeps it.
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

    /// Has this crate answer for the center when the app does not, and tells `on_claim` whether it
    /// does: false when the app has a delegate of its own, which stays, and then no owner hears of
    /// a tap. On the main thread it is done when this returns, and otherwise when the main thread
    /// gets to it. A half that wants the tap that starts the app calls it there before the launch
    /// ends.
    pub fn claim_delegate(&self, on_claim: Done<bool>) {
        self.center.install_delegate(on_claim);
    }

    /// Whether a tap is told to the owners now: false when the app has a delegate of its own, when
    /// there is no center, and when the main thread does not say so in time. Where nobody answers
    /// for the center, this crate does from here on.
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

    /// Opens the page for the app's notifications in the system's settings. Whether there is one:
    /// an iPhone has it, Mac Catalyst and the Mac have not.
    ///
    /// # Errors
    ///
    /// There is no notification center, or no answer in time. The page can open later then.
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

    /// Posts `notice` in `slot`, in place of what the slot has on screen. With `is_first` it raises
    /// a banner, and the app's delegate is looked at before; without, it replaces the one before it
    /// quietly.
    ///
    /// `landed` runs when the system takes the post, on a thread of its own, also after this gave
    /// up on it. It has the post removed when nobody wants it by then, on another thread: it waits
    /// for nothing.
    ///
    /// # Errors
    ///
    /// Nothing was posted, but for [`NoticeError::NotPosted`]: then the system can take the post
    /// later, and `landed` says so.
    ///
    /// **The newer text wins.** When something scheduled in `slot` was removed as it came due, this
    /// waits until that is on screen, or a second passed since its time, and posts then. That can
    /// take [`MAX_DUE_SHOW_WAIT_MS`] in all; past it the show has failed. Any other show waits for
    /// nothing.
    ///
    /// # Panics
    ///
    /// When the plugin has no such slot, and on the main thread.
    pub fn show(
        &self,
        slot: usize,
        is_first: bool,
        notice: &Notice<'_>,
        landed: impl FnOnce() + Send + 'static,
    ) -> Result<ShowAnswer, NoticeError> {
        self.post(slot, is_first, None, notice, landed)
    }

    /// Has the system deliver `notice` in `after_ms`, also when the app does not run then, in place
    /// of what the slot has scheduled. It raises a banner, as a first show does. What the slot has
    /// on screen stays until then.
    ///
    /// `landed` is as in [`show`](Notices::show): it runs when the system took it, which is before
    /// its time.
    ///
    /// # Errors
    ///
    /// As [`show`](Notices::show).
    ///
    /// # Panics
    ///
    /// As [`show`](Notices::show).
    pub fn schedule(
        &self,
        slot: usize,
        after_ms: NonZeroU32,
        notice: &Notice<'_>,
        landed: impl FnOnce() + Send + 'static,
    ) -> Result<ShowAnswer, NoticeError> {
        self.post(slot, true, Some(after_ms), notice, landed)
    }

    /// Whether a half may have the system keep the app awake for a call of its own, as Live Updates
    /// does for ActivityKit: not for 10 seconds after the system took such time back. It kills an
    /// app that holds a background task which began in them. The calls here keep to it by
    /// themselves.
    pub fn may_hold_app(&self) -> bool {
        let background = self.center.owners().background();
        background.may_hold(self.center.now())
    }

    /// The system took the time of a half's own background task back. Any thread.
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
        // A half removes nothing after a refusal, so an ended one that can still arrive would stay.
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
        // At the close a removal runs beside this post, and finds nothing while the post waits. A
        // post after it can outlive the process.
        if self.is_closing() {
            return Err(NoticeError::Closing);
        }
        // Nothing is handed over once such a call is over: its caller tells of a failure soon.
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

    /// Has the center's delegate set, where there is none. Without it the notification is posted
    /// all the same.
    fn wait_for_delegate(&self, bound: &Bound) {
        let wait = Bound::of(self.delegate_wait.min(bound.left()));
        let _ = ask(|done| self.center.install_delegate(done)).wait(&wait);
    }

    /// Gives `post` to the system. `landed` runs when it took the post, which goes again when it
    /// was removed meanwhile.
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

    /// Waits for a scheduled one of `slot` that was removed as it came due, so that a show made
    /// after this is the newer one to the system too. It takes until that one is on screen, or was
    /// refused by the delegate, and at most a second from its time.
    ///
    /// `None` when there is none to wait for. Else the bound of the whole show, which is a quarter
    /// longer than another's, and the one that did not come in time, and can still.
    ///
    /// # Errors
    ///
    /// The half closes, or the system did not answer in time.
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

    /// Looks whether the system lists `post`, which it took, and posts it once more when it lists
    /// `late` in its place, which came after all. Until `post` is listed, at most a second, and
    /// within `bound`, the show's own.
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
                // Not when it was removed meanwhile.
                let Some(id) = turn.begin() else { return };
                let again = Post {
                    id,
                    is_first: false,
                    ..*post
                };
                // Quietly: the first one has had its banner and its sound.
                let _is_taken = self.hand_over(&again, || {}).wait(bound);
                return;
            }
            self.center.pause(LOOK_MS);
        }
    }

    /// Asks for the removal of the notifications of `slots`, also of what an earlier run of the app
    /// left there, and waits for nothing. From now on the center's delegate shows none that was
    /// posted before. For a plugin that schedules nothing.
    ///
    /// # Panics
    ///
    /// When the plugin has no such slot.
    pub fn begin_removal<'a>(&'a self, slots: &'a [usize]) -> PendingRemoval<'a> {
        self.begin_removal_in(slots, Scope::Both)
    }

    /// Asks for the removal of what `slots` have on screen, also of what an earlier run of the app
    /// left there, and waits for nothing. What they have scheduled stays. From now on the center's
    /// delegate shows no show that was posted before.
    ///
    /// # Panics
    ///
    /// When the plugin has no such slot.
    pub fn begin_shown_removal<'a>(&'a self, slots: &'a [usize]) -> PendingRemoval<'a> {
        self.begin_removal_in(slots, Scope::Shown)
    }

    /// Asks for the removal of what `slots` have scheduled, also by an earlier run of the app, and
    /// waits for nothing. What they have on screen stays. From now on the center's delegate shows
    /// none that was scheduled before, also one whose time has just come.
    ///
    /// # Panics
    ///
    /// When the plugin has no such slot.
    pub fn begin_scheduled_removal<'a>(&'a self, slots: &'a [usize]) -> PendingRemoval<'a> {
        self.begin_removal_in(slots, Scope::Scheduled)
    }

    fn begin_removal_in<'a>(&'a self, slots: &'a [usize], scope: Scope) -> PendingRemoval<'a> {
        let has_all = slots.iter().all(|slot| *slot < self.names.count());
        assert!(has_all, "{NO_SUCH_SLOT}");
        self.posts.end_in(slots, scope);
        let began = self.center.now();
        let before = self.center.is_available().then(|| {
            // First: on a busy iPhone the calls below can take longer than the last task lasts.
            let hold = Hold::begin(&self.center, self.names, slots, scope);
            // Asked first and read later: the removal waits for no answer.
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

    /// Asks for the list that has what `scope` removes.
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

/// A removal that was asked for. [`finish`](PendingRemoval::finish) says what became of it.
#[must_use = "only `finish` tells whether the notifications are gone"]
pub struct PendingRemoval<'a> {
    notices: &'a Notices,
    slots: &'a [usize],
    scope: Scope,
    began: Instant,
    bound: Bound,
    /// What the system listed before it, and the app's time in the background; `None` without a
    /// center.
    before: Option<(Answer<Vec<NoticeId>>, Hold<'a>)>,
}

impl PendingRemoval<'_> {
    /// Looks until the system lists none of the notifications.
    ///
    /// # Errors
    ///
    /// One is still listed at the end of the wait, or the system did not say. The plugin asks
    /// again.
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

/// Removes the post `id`, which the system took just now, when it was removed before that: now, and
/// once more when it had the time to come on screen. The half that posted it does so too, unless it
/// closed meanwhile and another one of the plugin made the removal.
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

/// What a `UNAuthorizationStatus` lets the app do (`UNNotificationSettings.h:12-27`): authorized,
/// provisional (quiet notifications) and ephemeral (an app clip) let it post. Not determined,
/// denied and a status this crate does not know do not.
fn authorization_of(status: isize) -> Authorization {
    match status {
        0 => Authorization::NotAsked,
        2..=4 => Authorization::Allowed,
        _ => Authorization::Denied,
    }
}

/// How a notification shows that arrives while the app is in front, and whose owner says `shown`:
/// not at all when it is no plugin's (`None`) or was removed, as with no delegate.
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
