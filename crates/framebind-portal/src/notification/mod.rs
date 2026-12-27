//! The notifications that a half posts through the portal's
//! `org.freedesktop.portal.Notification`: the calls with their answers, the state of each slot, the
//! names and the texts. What a plugin shows, and when, is its half's.
//!
//! A slot's notification has one name in every run of the app, so a post replaces the one before
//! it, and a removal reaches what an earlier run left. A half listens to no signal here.
//!
//! **What an answer proves.** The portal answers a removal before the desktop carried it out, and a
//! portal of version 1 answers a post before that too, so a removal can overtake a post
//! (`xdg-desktop-portal` 1.18.4 and 1.20.0, `src/notification.c`): a half makes it twice
//! ([`RemovalAnswer::Asked`]). One that comes too soon behind its post is lost for good on two of
//! the desktops, so [`Notices::remove`] holds it back.

use std::any::Any;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures_lite::{FutureExt, future};
use zbus::Connection;
use zbus::zvariant::{OwnedValue, Value};

use crate::connection::{drive, within};

mod call;
mod desktop;
mod late;
mod names;
mod slots;
pub mod testing;
mod text;

#[cfg(test)]
mod tests;

use call::{Answers, Failure, method};
use desktop::Desktop;
use names::app_name;
use slots::Link;

pub use late::LateAnswer;
pub use slots::{ConnectionLife, SECOND_REMOVAL_MS};
pub use text::{DisplayHint, Notice, PostedText, Priority, TapAction, plain};

/// The panic for a slot that is not below the number of slots.
const NO_SUCH_SLOT: &str = "the half has no such slot";

/// The portal's interface for notifications.
const NOTIFICATION: &str = "org.freedesktop.portal.Notification";

/// The longest a show, an end or an end-all waits for the desktop, its connection and the hold of a
/// removal included, in milliseconds. Past it the call has failed: a half makes a removal again,
/// and hears of a post that lands late. The end of a lost or a last connection comes on top, up to
/// 500 ms for each.
pub const MAX_NOTIFY_CALL_MS: u32 = 2_000;

/// What became of a [`Notices::show`].
#[must_use = "a late answer is waited for"]
#[non_exhaustive]
pub enum ShowAnswer<const SLOTS: usize> {
    /// The portal took the post, which does not say that the desktop shows it.
    Shown,
    /// There is no portal, it did not start, or it takes no notifications from this app.
    NotificationsOff,
    /// It failed. The post may be on screen, or an ended one whose second removal was due when this
    /// one was refused: the half asks for the slot's removal, and [`Notices::remove`] knows of
    /// both.
    Failed,
    /// It failed, since the portal did not answer in time. The post can land later.
    Late(Box<LateAnswer<SLOTS>>),
}

/// What became of a removal.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a removal is asked for twice, and one that failed is made again"]
#[non_exhaustive]
pub enum RemovalAnswer<const SLOTS: usize> {
    /// The portal was asked. It can carry the removal out before the post ahead of it, so the half
    /// gives the value to [`Notices::remove_again`] after [`SECOND_REMOVAL_MS`], which leaves out
    /// the slots that were posted in since.
    Asked(SecondRemoval<SLOTS>),
    /// The portal was asked for the second time, and nothing more is to do.
    Done,
    /// There was nothing to ask for: no slot, or no portal and nothing posted.
    NothingToRemove,
    /// Something may be on screen: the half asks again with [`Notices::remove`], for the slots it
    /// has not posted in since.
    Failed,
}

/// The second removal that is due: the slots, and the posts it is for.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a post that the first removal overtook stays on screen"]
pub struct SecondRemoval<const SLOTS: usize>([Option<u64>; SLOTS]);

/// The notifications of one half, at most `SLOTS` at once. A slot is a number below that.
///
/// A call waits for the desktop at most [`MAX_NOTIFY_CALL_MS`], and up to 500 ms more for each
/// connection that it ends, so none runs on the UI thread. How long a connection lives is the
/// half's choice ([`ConnectionLife`]). One that was lost is made again within the same call.
///
/// Calls may come from several threads. Of two shows of one slot at once, the second fails, and so
/// does a removal beside a show of its slot, which could come too soon behind the post: a half that
/// ends what it shows asks for it once the show has returned. Once the half closes the removal is
/// made all the same.
pub struct Notices<const SLOTS: usize> {
    link: Arc<Link<SLOTS>>,
    /// The start of each name, the plugin's own.
    prefix: &'static str,
    /// The program's file name, read before an update can replace the file.
    program: String,
    /// The app in the names of its notifications (see [`app_name`]). Known at the first call: the
    /// host sets the app id after the app made its halves.
    name: OnceLock<String>,
    /// The desktop's portal puts a post beside the one it replaces ([`names::stacks_posts`]).
    stacks_posts: bool,
    /// [`MAX_NOTIFY_CALL_MS`], or a test's own.
    bound_ms: u32,
}

impl<const SLOTS: usize> Notices<SLOTS> {
    /// The notifications of a half on this desktop. It connects to nothing.
    ///
    /// The portal knows a notification by its name, `<prefix>-<app>-<slot>`, where the app is its
    /// id, else the program's file name. `prefix` is the plugin's own: two plugins with one would
    /// replace and remove each other's. It is the same in every version of the plugin, since a
    /// removal reaches what an earlier one left by its name alone. Nothing here can check that, so
    /// each half pins its own in a test.
    ///
    /// `drop_payload` drops the payload of a panic that is caught here, and does not panic itself:
    /// a half gives `framebind_text::unwind::drop_panic_payload`, since this crate uses no other of
    /// Framebind's.
    pub fn new(
        prefix: &'static str,
        connection_life: ConnectionLife,
        drop_payload: fn(Box<dyn Any + Send>),
    ) -> Notices<SLOTS> {
        let desktop = Desktop {
            connection_life,
            ..Desktop::here()
        };
        Notices::on(desktop, prefix, drop_payload)
    }

    fn on(
        desktop: Desktop,
        prefix: &'static str,
        drop_payload: fn(Box<dyn Any + Send>),
    ) -> Notices<SLOTS> {
        Notices {
            link: Arc::new(Link::new(
                desktop.bus,
                desktop.hold_ms,
                desktop.connection_life,
                desktop.test_id,
                drop_payload,
            )),
            prefix,
            program: desktop.program,
            name: OnceLock::new(),
            stacks_posts: desktop.stacks_posts,
            bound_ms: desktop.bound_ms,
        }
    }

    /// Posts `notice` in `slot`, in place of what the slot has on screen. While an earlier post of
    /// the slot is on its way, or its answer is late, it fails and posts nothing.
    ///
    /// # Panics
    ///
    /// When `slot` is not below `SLOTS`.
    pub fn show(&self, slot: usize, notice: &Notice<'_>) -> ShowAnswer<SLOTS> {
        assert!(slot < SLOTS, "{NO_SUCH_SLOT}");
        let _user = self.link.enter();
        let Some(_turn) = self.link.begin_show(slot) else {
            return ShowAnswer::Failed;
        };
        let mut unanswered = None;
        match self.try_post(slot, notice, &mut unanswered) {
            Some(Ok(())) => ShowAnswer::Shown,
            Some(Err(Failure::NoNotifications | Failure::CannotStart)) => {
                ShowAnswer::NotificationsOff
            }
            Some(Err(_)) => ShowAnswer::Failed,
            None => {
                let answers = unanswered.filter(Answers::is_awaited);
                let late = answers.and_then(|answers| LateAnswer::begin(&self.link, slot, answers));
                late.map_or(ShowAnswer::Failed, |late| ShowAnswer::Late(Box::new(late)))
            }
        }
    }

    /// Has the portal remove what `slots` hold, also what an earlier run of the app left there.
    /// Each removal waits until its post is old enough. One that comes [`SECOND_REMOVAL_MS`] or
    /// more after the first is the second, also for a half that asks by slots and not with
    /// [`remove_again`](Notices::remove_again).
    ///
    /// # Panics
    ///
    /// When `slots` goes past `SLOTS`.
    pub fn remove(&self, slots: Range<usize>) -> RemovalAnswer<SLOTS> {
        assert!(slots.end <= SLOTS, "{NO_SUCH_SLOT}");
        self.remove_slots(&slots.collect::<Vec<_>>())
    }

    /// As [`remove`](Notices::remove), for slots that are not side by side: one call, with one time
    /// limit, whatever is between them. Each slot is in the list once.
    ///
    /// # Panics
    ///
    /// When one of `slots` is not below `SLOTS`.
    pub fn remove_each(&self, slots: &[usize]) -> RemovalAnswer<SLOTS> {
        assert!(slots.iter().all(|slot| *slot < SLOTS), "{NO_SUCH_SLOT}");
        self.remove_slots(slots)
    }

    /// Makes the second removal of the slots that `second` is for and that were not posted in
    /// since, at least [`SECOND_REMOVAL_MS`] after the first; an earlier one counts as a first.
    /// With no portal it fails: a post that the first one overtook can be on screen when the portal
    /// is back.
    pub fn remove_again(&self, second: SecondRemoval<SLOTS>) -> RemovalAnswer<SLOTS> {
        self.remove_slots(&self.link.unposted(&second.0))
    }

    fn remove_slots(&self, slots: &[usize]) -> RemovalAnswer<SLOTS> {
        if slots.is_empty() {
            return RemovalAnswer::NothingToRemove;
        }
        let _user = self.link.enter();
        let link = &*self.link;
        // A post with no answer has no age: its removal could come too soon. The half asks for it
        // again once the answer came, or the show returned. At the close it is the last chance.
        let has_answer = |slot: &usize| link.is_closing() || !link.is_unanswered(*slot);
        let answered: Vec<usize> = slots.iter().copied().filter(has_answer).collect();
        if answered.is_empty() {
            return RemovalAnswer::Failed;
        }
        let has_all = answered.len() == slots.len();
        let taken = link.take_posts(slots);
        // Also after a portal that left. The one that takes its place knows the names when its
        // desktop keeps them, as GNOME's does; the GTK and the KDE portal have forgotten them.
        let mut was_lost = false;
        let is_lost = |failure| {
            let is_lost = matches!(failure, Failure::Disconnected | Failure::PortalLeft);
            was_lost |= is_lost;
            is_lost
        };
        let removed = self.run(is_lost, async |connection, is_known| {
            self.withdraw(connection, &answered).await?;
            // A portal that did not say that it knows the app may have looked under another's id.
            is_known.then_some(()).ok_or(Failure::Failed)
        });
        match removed {
            Some(Ok(())) if has_all => match link.note_removal(slots, &taken) {
                Some(owed) => RemovalAnswer::Asked(SecondRemoval(owed)),
                None => RemovalAnswer::Done,
            },
            // With nothing posted there is nothing to remove, as far as this run can know. What a
            // first removal took can still be there, and comes back with the portal.
            Some(Err(Failure::NoNotifications))
                if has_all
                    && !was_lost
                    && !taken.may_show.contains(&true)
                    && !link.owes_removal(slots) =>
            {
                RemovalAnswer::NothingToRemove
            }
            _ => {
                link.restore_posts(&taken);
                let had_none = removed == Some(Err(Failure::NoNotifications)) && !was_lost;
                if removed != Some(Ok(())) && !had_none {
                    // A portal had the removal, or may have, and did not say that it carried it
                    // out. With no portal the next call would find nothing to do.
                    link.note_lost_removal(&answered);
                }
                RemovalAnswer::Failed
            }
        }
    }

    /// Whether the portal has a registry for app ids (`xdg-desktop-portal` 1.19.4 and later), so
    /// that it knows the app by one id however it was started. An older one goes by the systemd unit
    /// that the program runs in: a program that the bus started for a tap has no id there, and its
    /// removals do not reach what a run from the menu posted. So a [`TapAction`] is posted only
    /// where this holds.
    ///
    /// Each call to the portal finds it out on the way. Before the first one this asks, for as long
    /// as any call; false when no portal says so.
    pub fn has_registry(&self) -> bool {
        if self.link.has_registry().is_none() {
            let _user = self.link.enter();
            // The connection's making tells the portal the id.
            let _ = self.run(|_| false, async |_, _| Ok(()));
        }
        self.link.has_registry().unwrap_or(false)
    }

    /// The half closes: a show under way posts nothing more, no wait for a late answer goes on, and
    /// the connection ends with the last removal. It waits for nothing and removes nothing: a
    /// removal that is still owed is made after it, with the calls as before.
    pub fn close(&self) {
        self.link.close();
    }

    /// Runs `work` on the connection within the bound; `None` past it. When the connection turns
    /// out to be lost, or when `is_lost` says so of a failure, `work` runs once more. It is told
    /// whether the portal can know the app on the connection.
    fn run<T>(
        &self,
        mut is_lost: impl FnMut(Failure) -> bool,
        mut work: impl AsyncFnMut(&Connection, bool) -> Result<T, Failure>,
    ) -> Option<Result<T, Failure>> {
        let mut attempt = async || {
            let (connection, is_known) = self.link.connection().await?;
            let done = work(&connection, is_known).or(drive(&connection)).await;
            if matches!(done, Err(Failure::Disconnected)) {
                self.link.give_up(&connection);
            }
            done
        };
        let attempts = async {
            match attempt().await {
                Err(failure) if is_lost(failure) => attempt().await,
                done => done,
            }
        };
        // A panic is a fault under this crate, in `zbus`, after which nothing is known.
        let link = &*self.link;
        link.caught(|| zbus::block_on(within(self.bound_ms, attempts)))
            .unwrap_or(Some(Err(Failure::PortalLeft)))
    }

    /// Posts `notice` within the bound; `None` past it, with what is still waited for in
    /// `unanswered`.
    fn try_post(
        &self,
        slot: usize,
        notice: &Notice<'_>,
        unanswered: &mut Option<Answers>,
    ) -> Option<Result<(), Failure>> {
        let link = &*self.link;
        let mut had_post = link.may_show(slot);
        // Read before the post begins, which forgets it.
        let owes_second = link.owes_second_of_post(slot);
        let mut was_lost = false;
        let posted = self.run(
            |failure| failure == Failure::Disconnected,
            async |connection, is_known| {
                if !is_known {
                    // It would come under another app's id, where no removal reaches it.
                    return Err(Failure::Failed);
                }
                if self.stacks_posts {
                    // Before a first show too: an earlier try, or an earlier notification of
                    // the slot, can have left a post there.
                    self.withdraw(connection, &[slot]).await?;
                    had_post = false;
                }
                if !link.begin_post(slot) {
                    return Err(Failure::Failed);
                }
                let posted = self.post(connection, slot, notice, unanswered).await;
                was_lost |= posted == Err(Failure::Disconnected);
                posted
            },
        );
        link.end_post(slot);
        match posted {
            // The first try's post may be on screen, whatever the second one found.
            Some(Err(_)) if was_lost => Some(Err(Failure::Disconnected)),
            // Nothing took the place of the ended one, which can be on screen. The slot keeps that,
            // and a failure has the half ask for its removal, which a refusal would not.
            Some(Err(failure)) if failure.is_refusal() && owes_second => Some(Err(Failure::Failed)),
            Some(Err(failure)) if failure.is_refusal() && !had_post => {
                link.take_posts(&[slot]);
                posted
            }
            _ => posted,
        }
    }

    /// The name of a slot's notification, the same in every run.
    fn notification_id(&self, slot: usize) -> String {
        let name = self
            .name
            .get_or_init(|| app_name(self.link.app_id(), &self.program));
        format!("{}-{name}-{slot}", self.prefix)
    }

    /// Posts `notice`. The answer is left in `unanswered` while it is waited for.
    async fn post(
        &self,
        connection: &Connection,
        slot: usize,
        notice: &Notice<'_>,
        unanswered: &mut Option<Answers>,
    ) -> Result<(), Failure> {
        let hint = notice.display_hint;
        let posted = self.add(connection, slot, notice, hint, unanswered).await;
        if posted != Err(Failure::InvalidArgument) || hint.is_none() {
            return posted;
        }
        // A portal of version 1 refuses a key it does not know, and has no way to hide anything. A
        // later one that refuses the hint is not asked without it.
        if version(&self.link, connection).await? > 1 {
            return posted;
        }
        if self.link.is_closing() {
            // The close's removal may be done, as before the first try.
            return Err(Failure::Failed);
        }
        self.add(connection, slot, notice, None, unanswered).await
    }

    /// Plasma keeps an expired notification in its history unless its priority is low.
    fn priority(&self, notice: &Notice<'_>) -> Priority {
        if self.stacks_posts {
            Priority::Low
        } else {
            notice.priority
        }
    }

    /// Asks for the post of `notice` with `display_hint`.
    async fn add(
        &self,
        connection: &Connection,
        slot: usize,
        notice: &Notice<'_>,
        display_hint: Option<DisplayHint>,
        unanswered: &mut Option<Answers>,
    ) -> Result<(), Failure> {
        let mut keys = HashMap::from([
            ("title", Value::from(notice.title.as_str())),
            ("priority", Value::from(self.priority(notice).name())),
        ]);
        if let Some(body) = &notice.body {
            keys.insert("body", Value::from(body.as_str()));
        }
        if let Some(hint) = display_hint {
            keys.insert("display-hint", Value::from(vec![hint.name()]));
        }
        if let Some(action) = &notice.tap_action
            && self.link.has_registry() == Some(true)
        {
            keys.insert(
                "default-action",
                Value::from(format!("app.{}", action.name)),
            );
            keys.insert("default-action-target", Value::from(action.target));
        }
        let message = method(NOTIFICATION, "AddNotification")
            .and_then(|call| call.build(&(self.notification_id(slot), keys)));
        let answers = unanswered.insert(Answers::of(connection));
        answers.send(&self.link, message).await?;
        let answered = answers.wait().await;
        *unanswered = None;
        answered.map(drop)
    }

    /// Asks for the removal of what `slots` hold, each once its post is old enough, and waits for
    /// every answer.
    async fn withdraw(&self, connection: &Connection, slots: &[usize]) -> Result<(), Failure> {
        let holds = slots
            .iter()
            .map(|slot| (self.link.removal_hold(*slot), *slot));
        let mut holds: Vec<(Duration, usize)> = holds.collect();
        holds.sort_unstable();
        let mut answers = Answers::of(connection);
        let mut held = Duration::ZERO;
        for (hold, slot) in holds {
            if hold > held {
                pause(hold - held).await;
                held = hold;
            }
            let message = method(NOTIFICATION, "RemoveNotification")
                .and_then(|call| call.build(&(self.notification_id(slot),)));
            answers.send(&self.link, message).await?;
        }
        answers.wait().await.map(drop)
    }
}

/// Waits for `time`.
async fn pause(time: Duration) {
    let time_ms = u32::try_from(time.as_micros().div_ceil(1_000)).unwrap_or(u32::MAX);
    within(time_ms, future::pending::<()>()).await;
}

/// The version of the portal's notifications.
async fn version<const SLOTS: usize>(
    link: &Link<SLOTS>,
    connection: &Connection,
) -> Result<u32, Failure> {
    let message = method("org.freedesktop.DBus.Properties", "Get")
        .and_then(|call| call.build(&(NOTIFICATION, "version")));
    let mut answers = Answers::of(connection);
    answers.send(link, message).await?;
    let answer = answers.wait().await?.ok_or(Failure::Failed)?;
    let version = answer.body().deserialize::<OwnedValue>();
    let version = version.ok().and_then(|version| u32::try_from(version).ok());
    version.ok_or(Failure::Failed)
}
