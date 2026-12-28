//! Notifications through the portal's `org.freedesktop.portal.Notification`: the calls and their
//! answers, the state of each slot, the names and the texts. The half decides what to show and
//! when.
//!
//! A slot's notification has the same name in every run of the app, so a post replaces the one
//! before it and a removal reaches what an earlier run left.
//!
//! The portal answers a removal before the desktop has carried it out, and a portal of version 1
//! does the same for a post (`src/notification.c` in `xdg-desktop-portal` 1.18.4 and 1.20.0). A
//! removal can therefore overtake a post, so a half removes twice ([`RemovalAnswer::Asked`]). On
//! two desktops a removal that comes too soon after its post loses the notification for good, so
//! [`Notices::remove`] holds it back.

use std::any::Any;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures_lite::FutureExt;
use zbus::message::Message;
use zbus::{OwnedVariant, Variant};

use crate::connection::{Connection, block_on, drive};

mod call;
mod desktop;
#[cfg(fuzzing)]
pub(crate) mod fuzz_entry;
mod late;
mod names;
mod slots;
pub mod testing;
mod text;

#[cfg(test)]
pub(crate) mod tests;

use call::{Answers, Failure, method};
use desktop::Desktop;
use names::app_name;
use slots::Link;

pub use late::LateAnswer;
pub use slots::{ConnectionLife, SECOND_REMOVAL_MS};
pub use text::{DisplayHint, Notice, PostedText, Priority, TapAction, plain};

const NO_SUCH_SLOT: &str = "the half has no such slot";

const NOTIFICATION: &str = "org.freedesktop.portal.Notification";

/// The longest a call waits for the desktop, in milliseconds, including the connection and the time
/// a removal is held back. After that it has failed. Ending a connection can add up to 500 ms each.
pub const MAX_NOTIFY_CALL_MS: u32 = 2_000;

/// The result of [`Notices::show`].
#[must_use = "a late answer is waited for"]
#[non_exhaustive]
pub enum ShowAnswer<const SLOTS: usize> {
    /// The portal took the post. The desktop may still not show it.
    Shown,
    /// There is no portal, it did not start, or it takes no notifications from this app.
    NotificationsOff,
    /// It failed. The post, or an ended one whose second removal was still due, may be on screen,
    /// so ask for the slot's removal.
    Failed,
    /// The portal did not answer in time. The post can still land.
    Late(Box<LateAnswer<SLOTS>>),
}

/// The result of a removal.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a removal is asked for twice, and one that failed is made again"]
#[non_exhaustive]
pub enum RemovalAnswer<const SLOTS: usize> {
    /// The portal was asked, but the removal can overtake the post before it. Pass the value to
    /// [`Notices::remove_again`] after [`SECOND_REMOVAL_MS`].
    Asked(SecondRemoval<SLOTS>),
    /// The portal was asked for the second time. Nothing is left to do.
    Done,
    /// There was nothing to ask for: no slot, or no portal and nothing posted.
    NothingToRemove,
    /// Something may be on screen. Call [`Notices::remove`] again for the slots without a newer
    /// post.
    Failed,
}

/// A second removal that is due: its slots, and the post of each that it is for.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a post that the first removal overtook stays on screen"]
pub struct SecondRemoval<const SLOTS: usize>([Option<u64>; SLOTS]);

/// The notifications of one half, at most `SLOTS` at once. A slot is a number below that.
///
/// A call blocks for up to [`MAX_NOTIFY_CALL_MS`], and up to 500 ms more for each connection it
/// ends, so never call it on the UI thread. A lost connection is made again within the same call.
/// [`ConnectionLife`] decides how long one is kept.
///
/// Calls may come from several threads. Of two shows of one slot at once, the second fails. So does
/// a removal beside a show of its slot, which could come too soon after the post, unless the half
/// has closed: ask for it once the show has returned.
pub struct Notices<const SLOTS: usize> {
    link: Arc<Link<SLOTS>>,
    prefix: &'static str,
    program: String,
    /// The app's part of the names (see [`app_name`]). Set at the first call, since the host sets
    /// the app id after the app has made its halves.
    name: OnceLock<String>,
    stacks_posts: bool,
    bound_ms: u32,
}

impl<const SLOTS: usize> Notices<SLOTS> {
    /// The notifications of a half on this desktop. It connects to nothing yet.
    ///
    /// The portal knows a notification by its name, `<prefix>-<app>-<slot>`, where the app is its
    /// id or else the program's file name. `prefix` must be unique to the plugin, or two plugins
    /// would replace and remove each other's notifications. Keep it the same in every version,
    /// since a removal finds what an earlier one left by its name alone. Nothing here checks
    /// either.
    ///
    /// `drop_payload` drops the payload of a panic caught here and must not panic itself.
    /// `framebind_text::unwind::drop_panic_payload` does that.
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
        let mut link = Link::new(
            desktop.bus,
            desktop.hold_ms,
            desktop.connection_life,
            desktop.test_id,
            drop_payload,
        );
        link.clock = desktop.clock;
        Notices {
            link: Arc::new(link),
            prefix,
            program: desktop.program,
            name: OnceLock::new(),
            stacks_posts: desktop.stacks_posts,
            bound_ms: desktop.bound_ms,
        }
    }

    /// Posts `notice` in `slot`, in place of what the slot has on screen. It fails while an earlier
    /// post of the slot is on its way or its answer is late.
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

    /// Removes what `slots` hold, including what an earlier run of the app left there. Each removal
    /// waits until its post is old enough. A call [`SECOND_REMOVAL_MS`] or more after the first
    /// counts as the second removal, as [`remove_again`](Notices::remove_again) does.
    ///
    /// # Panics
    ///
    /// When `slots` goes past `SLOTS`.
    pub fn remove(&self, slots: Range<usize>) -> RemovalAnswer<SLOTS> {
        assert!(slots.end <= SLOTS, "{NO_SUCH_SLOT}");
        self.remove_slots(&slots.collect::<Vec<_>>())
    }

    /// [`remove`](Notices::remove) for any list of slots, in one call with one time limit. List
    /// each slot once.
    ///
    /// # Panics
    ///
    /// When one of `slots` is not below `SLOTS`.
    pub fn remove_each(&self, slots: &[usize]) -> RemovalAnswer<SLOTS> {
        assert!(slots.iter().all(|slot| *slot < SLOTS), "{NO_SUCH_SLOT}");
        self.remove_slots(slots)
    }

    /// Makes the second removal, leaving out slots with a newer post. Call it at least
    /// [`SECOND_REMOVAL_MS`] after the first: an earlier one counts as a first again. Without a
    /// portal it fails, since the notification can still be there when the portal is back.
    pub fn remove_again(&self, second: SecondRemoval<SLOTS>) -> RemovalAnswer<SLOTS> {
        self.remove_slots(&self.link.unposted(&second.0))
    }

    fn remove_slots(&self, slots: &[usize]) -> RemovalAnswer<SLOTS> {
        if slots.is_empty() {
            return RemovalAnswer::NothingToRemove;
        }
        let _user = self.link.enter();
        let link = &*self.link;
        // A post with no answer has no age, so its removal could come too soon. The half asks again
        // later. At the close there is no later, so it is made all the same.
        let has_answer = |slot: &usize| link.is_closing() || !link.is_unanswered(*slot);
        let answered: Vec<usize> = slots.iter().copied().filter(has_answer).collect();
        if answered.is_empty() {
            return RemovalAnswer::Failed;
        }
        let has_all = answered.len() == slots.len();
        let taken = link.take_posts(slots);
        // Tried again after a portal left. GNOME keeps the names for the portal that takes its
        // place, the GTK and the KDE portal do not.
        let mut was_lost = false;
        let is_lost = |failure| {
            let is_lost = matches!(failure, Failure::Disconnected | Failure::PortalLeft);
            was_lost |= is_lost;
            is_lost
        };
        let removed = self.run(is_lost, async |connection, is_known| {
            self.withdraw(connection, &answered).await?;
            // A portal that may not know the app may have looked under another id.
            is_known.then_some(()).ok_or(Failure::Failed)
        });
        match removed {
            Some(Ok(())) if has_all => match link.note_removal(slots, &taken) {
                Some(owed) => RemovalAnswer::Asked(SecondRemoval(owed)),
                None => RemovalAnswer::Done,
            },
            // Nothing was posted, so there is nothing to remove. What a first removal was for can
            // still be there, and comes back with the portal.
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
                    // A portal may have the removal and did not confirm it. Without this note a
                    // next call with no portal would report nothing to remove.
                    link.note_lost_removal(&answered);
                }
                RemovalAnswer::Failed
            }
        }
    }

    /// Whether the portal has a registry for app ids (`xdg-desktop-portal` 1.19.4 and later).
    /// Without one, a program that the bus started for a tap has no id, and its removals do not
    /// reach what a run from the menu posted. So a [`TapAction`] is posted only where this is true.
    ///
    /// Every call to the portal finds it out. Before the first one this asks, and blocks as long as
    /// any call. False when no portal answers.
    pub fn has_registry(&self) -> bool {
        if self.link.has_registry().is_none() {
            let _user = self.link.enter();
            // Making the connection registers the app.
            let _ = self.run(|_| false, async |_, _| Ok(()));
        }
        self.link.has_registry().unwrap_or(false)
    }

    /// Closes the half: a running show posts nothing more, waits for late answers end, and the
    /// connection ends with the last removal. It does not block, and removes nothing. Removals
    /// still work afterwards.
    pub fn close(&self) {
        self.link.close();
    }

    /// Runs `work` on the connection within the time limit, `None` after it, and once more if the
    /// connection was lost or `is_lost` says so. `work` is told whether the portal can know the
    /// app.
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
        // A panic comes from `zbus`, and leaves unknown what the portal did.
        let link = &*self.link;
        link.caught(|| block_on(link.clock.within(self.bound_ms, attempts)))
            .unwrap_or(Some(Err(Failure::PortalLeft)))
    }

    /// Posts `notice` within the time limit. After it the result is `None`, and `unanswered` holds
    /// what is still waited for.
    fn try_post(
        &self,
        slot: usize,
        notice: &Notice<'_>,
        unanswered: &mut Option<Answers>,
    ) -> Option<Result<(), Failure>> {
        let link = &*self.link;
        let mut had_post = link.may_show(slot);
        // Read first: `begin_post` clears it.
        let owes_second = link.owes_second_of_post(slot);
        let mut was_lost = false;
        let posted = self.run(
            |failure| failure == Failure::Disconnected,
            async |connection, is_known| {
                if !is_known {
                    // It would be filed under another app's id, where no removal reaches it.
                    return Err(Failure::Failed);
                }
                if self.stacks_posts {
                    // Before a first show too: an earlier try, or an earlier notification of the
                    // slot, can have left a post there.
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
            // The ended notification was not replaced and can be on screen. A failure makes the
            // half ask for its removal, a refusal would not.
            Some(Err(failure)) if failure.is_refusal() && owes_second => Some(Err(Failure::Failed)),
            Some(Err(failure)) if failure.is_refusal() && !had_post => {
                link.take_posts(&[slot]);
                posted
            }
            _ => posted,
        }
    }

    fn notification_id(&self, slot: usize) -> String {
        let name = self
            .name
            .get_or_init(|| app_name(self.link.app_id(), &self.program));
        format!("{}-{name}-{slot}", self.prefix)
    }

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
        // A portal of version 1 refuses keys it does not know. A later one refused the hint itself,
        // and it is not dropped then.
        if version(&self.link, connection).await? > 1 {
            return posted;
        }
        if self.link.is_closing() {
            // The close's removal may be done already.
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

    async fn add(
        &self,
        connection: &Connection,
        slot: usize,
        notice: &Notice<'_>,
        display_hint: Option<DisplayHint>,
        unanswered: &mut Option<Answers>,
    ) -> Result<(), Failure> {
        let mut keys = HashMap::from([
            ("title", Variant::from(notice.title.as_str())),
            ("priority", Variant::from(self.priority(notice).name())),
        ]);
        if let Some(body) = &notice.body {
            keys.insert("body", Variant::from(body.as_str()));
        }
        if let Some(hint) = display_hint {
            keys.insert("display-hint", Variant::from(vec![hint.name()]));
        }
        if let Some(action) = &notice.tap_action
            && self.link.has_registry() == Some(true)
        {
            keys.insert(
                "default-action",
                Variant::from(format!("app.{}", action.name)),
            );
            keys.insert("default-action-target", Variant::from(action.target));
        }
        let message =
            method(NOTIFICATION, "AddNotification").build(&(self.notification_id(slot), keys));
        let answers = unanswered.insert(Answers::of(connection));
        answers.send(&self.link, message).await?;
        let answered = answers.wait().await;
        *unanswered = None;
        answered.map(drop)
    }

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
                let time = (hold - held).as_micros().div_ceil(1_000);
                let time_ms = u32::try_from(time).unwrap_or(u32::MAX);
                self.link.clock.hold_removal(time_ms).await;
                held = hold;
            }
            let message =
                method(NOTIFICATION, "RemoveNotification").build(&(self.notification_id(slot),));
            answers.send(&self.link, message).await?;
        }
        answers.wait().await.map(drop)
    }
}

async fn version<const SLOTS: usize>(
    link: &Link<SLOTS>,
    connection: &Connection,
) -> Result<u32, Failure> {
    let message =
        method("org.freedesktop.DBus.Properties", "Get").build(&(NOTIFICATION, "version"));
    let mut answers = Answers::of(connection);
    answers.send(link, message).await?;
    let answer = answers.wait().await?.ok_or(Failure::Failed)?;
    read_version(&answer).ok_or(Failure::Failed)
}

fn read_version(answer: &Message) -> Option<u32> {
    let version = answer.body().deserialize::<OwnedVariant>().ok()?;
    u32::try_from(version).ok()
}
