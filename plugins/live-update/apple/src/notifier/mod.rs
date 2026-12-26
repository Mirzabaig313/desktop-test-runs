//! A live update as a notification: what is posted, how long a call waits for the system, and when a
//! notification is gone for certain. It knows the system's calls only as a [`Center`], so every host
//! tests it.
//!
//! **Gone for certain.** The system removes a notification with no answer, and delivers a posted one
//! some time after it took the post: with the app in front, once the center's delegate said so on
//! the main thread. So an end that finds nothing in the system's list proves nothing about a post
//! made just before. [`Posts`] remembers what each slot's newest post was, and the end answers
//! [`Removal::Done`] only when that post was seen in the list and is gone from it, or when a second
//! end, a second later, finds nothing. The delegate, which the same [`Posts`] tells what ended,
//! shows nothing of an ended live update.

mod posts;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_plugin_live_update::platform::{
    LatePost, Outcome, PostedContent, PostedLockScreen, Removal,
};

pub(crate) use posts::Posts;

use crate::wait::{Answer, Bound, Done, ask, failed};

/// The longest one call waits for notification services, in milliseconds, all its questions
/// together. A show past it is answered as failed, and ended if it is posted after all.
pub(crate) const MAX_NOTICE_WAIT_MS: u32 = 2_000;

/// The longest a first show waits for the main thread to set the center's delegate, in
/// milliseconds. Past it the notification is posted all the same, and does not show if the app is in
/// front and stays there.
pub(crate) const MAX_DELEGATE_WAIT_MS: u32 = 500;

/// The time between two looks at the list for a notification that was told to go, in milliseconds.
pub(crate) const LOOK_MS: u32 = 20;

/// `UNNotificationPresentationOptionList` (`UNUserNotificationCenter.h:85`).
const PRESENT_IN_LIST: usize = 1 << 3;
/// `UNNotificationPresentationOptionBanner` (`UNUserNotificationCenter.h:86`).
const PRESENT_BANNER: usize = 1 << 4;

/// What became of a post.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PostAnswer {
    /// The system took it.
    Posted,
    /// The app may not post notifications.
    NotAllowed,
    Failed,
}

/// A notification of this crate's: its slot, and the number of its post in its run of the app. None
/// is a text of the app's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoticeId {
    pub(crate) slot: usize,
    /// The run of the app that posted it; 0 for none that says.
    pub(crate) run: u64,
    pub(crate) number: u64,
}

/// A notification to post.
pub(crate) struct Notice<'a> {
    pub(crate) id: NoticeId,
    /// Whether it raises a banner.
    pub(crate) is_first: bool,
    pub(crate) title: &'a str,
    pub(crate) body: Option<&'a str>,
}

impl<'a> Notice<'a> {
    /// `content`, as much as its lock screen mode lets out: a hidden one shows its title only. A
    /// mode this crate does not know counts as hidden.
    fn of(id: NoticeId, is_first: bool, content: &PostedContent<'a>) -> Notice<'a> {
        let shows_text = matches!(
            content.lock_screen,
            PostedLockScreen::Shown | PostedLockScreen::ShownUnlessUserHidesContent { .. }
        );
        Notice {
            id,
            is_first,
            title: content.title,
            body: content.text.filter(|_| shows_text),
        }
    }
}

/// The app's notification center. Each `done` may be called late or never, on any thread; no method
/// waits for it.
pub(crate) trait Center: Send + Sync {
    /// Whether this program can have a center. The other methods do nothing without one.
    fn is_available(&self) -> bool;
    /// `UNAuthorizationStatus` as it is now.
    fn read_status(&self, done: Done<isize>);
    /// Asks the user, if they were not asked before.
    fn request_authorization(&self, done: Done<()>);
    /// Sets the center's delegate, on the main thread, if the app has none.
    fn install_delegate(&self, done: Done<()>);
    /// Posts `notice` in place of its slot's.
    fn post(&self, notice: &Notice<'_>, done: Done<PostAnswer>);
    /// This crate's notifications in the system's list.
    fn list(&self, done: Done<Vec<NoticeId>>);
    fn remove(&self, slots: &[usize]);
    /// Holds this thread, which is never the main one, for `millis`.
    fn pause(&self, millis: u32);
}

pub(crate) struct Notifier {
    center: Arc<dyn Center>,
    posts: Arc<Posts>,
    /// The half closed.
    closing: Arc<AtomicBool>,
    wait: Duration,
    delegate_wait: Duration,
}

impl Notifier {
    pub(crate) fn new(center: Arc<dyn Center>, posts: Arc<Posts>) -> Notifier {
        Notifier {
            center,
            posts,
            closing: Arc::default(),
            wait: Duration::from_millis(MAX_NOTICE_WAIT_MS.into()),
            delegate_wait: Duration::from_millis(MAX_DELEGATE_WAIT_MS.into()),
        }
    }

    /// The same notifier, which waits for the system no longer than `wait`.
    #[cfg(test)]
    pub(crate) fn with_wait(self, wait: Duration) -> Notifier {
        Notifier {
            wait,
            delegate_wait: wait,
            ..self
        }
    }

    /// What the half sets when it closes.
    pub(crate) fn closing(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.closing)
    }

    /// Whether the half closed.
    pub(crate) fn is_closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    /// Whether the app may post notifications now.
    pub(crate) fn is_allowed(&self) -> Result<bool, PluginError> {
        self.is_allowed_within(&Bound::of(self.wait))
    }

    fn is_allowed_within(&self, bound: &Bound) -> Result<bool, PluginError> {
        if !self.center.is_available() {
            return Err(PluginError::Missing);
        }
        let status = ask(|done| self.center.read_status(done)).wait(bound);
        status
            .map(is_authorized)
            .ok_or_else(|| failed("no answer from notification services"))
    }

    /// Asks the user, and then tells `on_allowed` what [`is_allowed`](Notifier::is_allowed) says.
    /// It waits for nothing: the answer is the user's, and comes when they give it.
    pub(crate) fn request(&self, on_allowed: Done<Result<bool, PluginError>>) {
        if !self.center.is_available() {
            return on_allowed(Err(PluginError::Missing));
        }
        let center = Arc::clone(&self.center);
        self.center.request_authorization(Box::new(move |()| {
            center.read_status(Box::new(move |status| {
                on_allowed(Ok(is_authorized(status)))
            }));
        }));
    }

    pub(crate) fn show(
        &self,
        slot: usize,
        is_first: bool,
        content: &PostedContent<'_>,
        late: LatePost,
    ) -> Result<Outcome, PluginError> {
        let bound = Bound::of(self.wait);
        let ends = self.posts.ends(slot);
        if !self.is_allowed_within(&bound)? {
            return Ok(Outcome::NotificationsOff);
        }
        if is_first {
            let wait = Bound::of(self.delegate_wait.min(bound.left()));
            // Without the delegate the notification is posted all the same.
            let _ = ask(|done| self.center.install_delegate(done)).wait(&wait);
        }
        // At the close a removal runs beside this show, and finds nothing while the show waits. A post
        // after it can outlive the process.
        if self.is_closing() {
            return Err(PluginError::HostGone);
        }
        let Some(id) = self.posts.begin(slot, ends) else {
            return Err(failed("the live update ended"));
        };
        let notice = Notice::of(id, is_first, content);
        let posts = Arc::clone(&self.posts);
        let answer = ask(|done| {
            let done = move |answer| {
                if answer == PostAnswer::Posted {
                    posts.landed(slot);
                    late.landed();
                }
                done(answer);
            };
            self.center.post(&notice, Box::new(done));
        });
        match answer.wait(&bound) {
            Some(PostAnswer::Posted) => Ok(Outcome::Shown),
            Some(PostAnswer::NotAllowed) => Ok(Outcome::NotificationsOff),
            Some(PostAnswer::Failed) | None => Err(failed("the notification was not posted")),
        }
    }

    /// Asks for the removal of the notifications of `slots`, and waits for nothing.
    pub(crate) fn begin_end<'a>(&'a self, slots: &'a [usize]) -> Ending<'a> {
        self.posts.end(slots);
        let before = self.center.is_available().then(|| {
            // Asked first and read later: the removal waits for no answer.
            let before = ask(|done| self.center.list(done));
            self.center.remove(slots);
            before
        });
        Ending {
            notifier: self,
            slots,
            bound: Bound::of(self.wait),
            before,
        }
    }
}

/// A removal that was asked for.
pub(crate) struct Ending<'a> {
    notifier: &'a Notifier,
    slots: &'a [usize],
    bound: Bound,
    /// What the system listed before it; `None` without a center.
    before: Option<Answer<Vec<NoticeId>>>,
}

impl Ending<'_> {
    /// Looks until the system lists none of the notifications.
    ///
    /// # Errors
    ///
    /// One is still listed at the end of the wait, or the system did not say.
    pub(crate) fn finish(self) -> Result<Removal, PluginError> {
        let Some(before) = self.before else {
            return Ok(Removal::Done);
        };
        let (center, slots) = (&self.notifier.center, self.slots);
        let no_answer = || failed("no answer from notification services");
        let mut seen = before.wait(&self.bound).ok_or_else(no_answer)?;
        loop {
            let listed = ask(|done| center.list(done)).wait(&self.bound);
            let mut listed = listed.ok_or_else(no_answer)?;
            listed.retain(|id| slots.contains(&id.slot));
            if listed.is_empty() {
                return Ok(self.notifier.posts.settle(slots, &seen));
            }
            seen.append(&mut listed);
            if self.bound.left().is_zero() {
                return Err(failed("the notification was not removed"));
            }
            center.remove(slots);
            center.pause(LOOK_MS);
        }
    }
}

/// Whether a `UNAuthorizationStatus` lets the app post: authorized, provisional (quiet
/// notifications) and ephemeral (an app clip), `UNNotificationSettings.h:12-27`. Not determined,
/// denied and a status this crate does not know do not.
fn is_authorized(status: isize) -> bool {
    matches!(status, 2..=4)
}

/// The presentation options for a notification that arrives while the app is in front: none for one
/// that is not this crate's (`None`) or whose live update ended, as with no delegate.
pub(crate) fn presentation(posts: &Posts, notice: Option<NoticeId>, raises_banner: bool) -> usize {
    match notice {
        Some(id) if !posts.is_over(id) && raises_banner => PRESENT_IN_LIST | PRESENT_BANNER,
        Some(id) if !posts.is_over(id) => PRESENT_IN_LIST,
        _ => 0,
    }
}
