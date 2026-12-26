//! The plugin's [`LiveSurface`] on Linux, over the desktop portal's
//! `org.freedesktop.portal.Notification` on the session bus, through `zbus`.
//!
//! A slot's notification has one name in every run of the app, so a post replaces the one before
//! it, and a removal reaches what an earlier run left. Each `show`, `end` and `end_all` takes at
//! most [`MAX_NOTIFY_CALL_MS`], and what it waits for is an answer to a call: the half listens to
//! no signal, so a click on a notification tells the app nothing.
//!
//! **What an answer proves.** The portal answers a removal before the desktop carried it out, and
//! a portal of version 1 answers a post before that too, so a removal can overtake a post
//! (`xdg-desktop-portal` 1.18.4 and 1.20.0, `src/notification.c`). A removal is therefore
//! [`Removal::Asked`], and the engine makes it twice. One that comes too soon behind its post is
//! lost for good on two of the desktops, so it is held back ([`REMOVAL_HOLD_MS`]).
//!
//! **A post that its show gave up on** can land later. The thread `framebind-live-late` waits for
//! its answer and tells the engine. It is made for that alone, one for each slot at most, and ends
//! with the answer, the connection or the half's close. Meanwhile the slot sends no other post, and
//! its removal, which would come too soon, has failed.
//!
//! **Who the app is.** The portal keeps notifications by app id and name, so `framebind-portal`
//! tells it the app's id before each call here.
//!
//! The connection is [`link`]'s, and one that was lost is made again within the same call.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use framebind_core::plugin::{HALF_FAILED_CODE, PluginError};
use framebind_plugin_live_update::platform::{
    LatePost, LiveSurface, OnAccess, Outcome, PostedContent, Removal, ShowReply,
};
use framebind_plugin_live_update::{Access, MAX_LIVE_UPDATES, Promotion, PromotionAccess};
use framebind_portal::{Bus, drive, within};
use futures_lite::{FutureExt, future};
use zbus::Connection;
use zbus::zvariant::{OwnedValue, Value};

use crate::half::OnClose;
use crate::portal_notice::{Notice, Priority};

mod call;
mod link;

#[cfg(test)]
mod tests;

use call::{Answers, Failure, method};
use link::{LateWait, Link, REMOVAL_HOLD_MS, caught};

const NOTIFICATION: &str = "org.freedesktop.portal.Notification";

/// The longest a show, an end or an end-all waits for the desktop, its connection and the hold of a
/// removal included, in milliseconds. Past it the call has failed: the engine makes a removal
/// again, and hears of a post that lands late. The end of a lost or a last connection comes on top,
/// up to 500 ms for each.
const MAX_NOTIFY_CALL_MS: u32 = 2_000;

/// The thread that waits for the answer of a post that its show gave up on.
const LATE_THREAD: &str = "framebind-live-late";

/// The longest name of the app in a notification's, in bytes.
const MAX_NAME_BYTES: usize = 128;

/// The portal's notifications as the plugin's live statuses.
pub(crate) struct PortalSurface {
    link: Arc<Link>,
    /// The program's file name, read before an update can replace the file.
    program: String,
    /// The app in the names of its notifications (see [`app_name`]). Known at the first call: the
    /// host sets the app id after the app made its halves.
    name: OnceLock<String>,
    /// The desktop's portal puts a post beside the one it replaces (see [`is_plasma`]).
    stacks_posts: bool,
    /// [`MAX_NOTIFY_CALL_MS`], or a test's own.
    bound_ms: u32,
}

impl PortalSurface {
    /// A surface over the session bus. It connects to nothing.
    pub(crate) fn new() -> PortalSurface {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let program = std::env::current_exe().unwrap_or_default();
        let program = program.file_name().unwrap_or_default().to_string_lossy();
        let stacks_posts = is_plasma(&desktop);
        PortalSurface::on(Bus::Session, stacks_posts, &program, REMOVAL_HOLD_MS)
    }

    fn on(bus: Bus, stacks_posts: bool, program: &str, hold_ms: u32) -> PortalSurface {
        PortalSurface {
            link: Arc::new(Link::new(bus, hold_ms)),
            program: program.to_owned(),
            name: OnceLock::new(),
            stacks_posts,
            bound_ms: MAX_NOTIFY_CALL_MS,
        }
    }

    /// What the half calls as it closes: a show under way posts nothing more, and the connection
    /// ends with the last removal.
    pub(crate) fn on_close(&self) -> OnClose {
        let link = Arc::clone(&self.link);
        Box::new(move || link.close())
    }

    /// The name of a slot's notification, the same in every run.
    fn notification_id(&self, slot: usize) -> String {
        let name = self
            .name
            .get_or_init(|| app_name(framebind_portal::app_id(), &self.program));
        format!("framebind-live-update-{name}-{slot}")
    }

    /// Runs `work` on the connection within the bound; `None` past it. When the connection turns
    /// out to be lost, or when `is_lost` says so of a failure, `work` runs once more.
    fn run<T>(
        &self,
        is_lost: impl Fn(Failure) -> bool,
        mut work: impl AsyncFnMut(&Connection) -> Result<T, Failure>,
    ) -> Option<Result<T, Failure>> {
        let mut attempt = async || {
            let connection = self.link.connection().await;
            let connection = connection.ok_or(Failure::NoNotifications)?;
            let done = work(&connection).or(drive(&connection)).await;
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
        caught(|| zbus::block_on(within(self.bound_ms, attempts)))
            .unwrap_or(Some(Err(Failure::PortalLeft)))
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
        self.add(connection, slot, notice, None, unanswered).await
    }

    /// Asks for the post of `notice` with `display_hint`.
    async fn add(
        &self,
        connection: &Connection,
        slot: usize,
        notice: &Notice<'_>,
        display_hint: Option<&str>,
        unanswered: &mut Option<Answers>,
    ) -> Result<(), Failure> {
        let mut keys = HashMap::from([
            ("title", Value::from(notice.title.as_str())),
            ("priority", Value::from(notice.priority.name())),
        ]);
        if let Some(body) = &notice.body {
            keys.insert("body", Value::from(body.as_str()));
        }
        if let Some(hint) = display_hint {
            keys.insert("display-hint", Value::from(vec![hint]));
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
        let mut was_lost = false;
        let posted = self.run(
            |failure| failure == Failure::Disconnected,
            async |connection| {
                if self.stacks_posts {
                    // Before a first show too: an earlier try, or an earlier live update of the
                    // slot, can have left a post there.
                    self.withdraw(connection, &[slot]).await?;
                    had_post = false;
                }
                if link.is_closing() {
                    // The close's removal may be done.
                    return Err(Failure::Failed);
                }
                link.begin_post(slot);
                let posted = self.post(connection, slot, notice, unanswered).await;
                was_lost |= posted == Err(Failure::Disconnected);
                posted
            },
        );
        link.end_post(slot);
        match posted {
            // The first try's post may be on screen, whatever the second one found.
            Some(Err(_)) if was_lost => Some(Err(Failure::Disconnected)),
            Some(Err(failure)) if failure.is_refusal() && !had_post => {
                link.take_posts(slot..slot + 1);
                posted
            }
            _ => posted,
        }
    }

    /// Has the portal remove what `slots` hold.
    fn remove(&self, slots: Range<usize>) -> Result<Removal, PluginError> {
        let _user = self.link.enter();
        let link = &*self.link;
        // A post with no answer has no age: its removal could come too soon. The answer has the
        // engine ask for it at once. At the close it is the last chance.
        let has_answer = |slot: &usize| link.is_closing() || !link.is_late(*slot);
        let answered: Vec<usize> = slots.clone().filter(has_answer).collect();
        if answered.is_empty() {
            return Err(failed());
        }
        let has_all = answered.len() == slots.len();
        let posts = link.take_posts(slots);
        // Also after a portal that left: the one that takes its place knows the names, or its
        // desktop does.
        let is_lost = |failure| matches!(failure, Failure::Disconnected | Failure::PortalLeft);
        let removed = self.run(is_lost, async |connection| {
            self.withdraw(connection, &answered).await
        });
        match removed {
            Some(Ok(())) if has_all => Ok(Removal::Asked),
            // With nothing posted there is nothing to remove, as far as this run can know.
            Some(Err(Failure::NoNotifications)) if has_all && !posts.contains(&true) => {
                Ok(Removal::Done)
            }
            _ => {
                link.restore_posts(posts);
                Err(failed())
            }
        }
    }
}

impl LiveSurface for PortalSurface {
    /// The portal tells no app whether its notifications show.
    fn access(&self) -> Result<Access, PluginError> {
        Ok(Access::new(true, PromotionAccess::Unsupported, 0))
    }

    /// There is no such dialog: the portal takes a first post without asking.
    fn request_notifications(&self, on_access: OnAccess) {
        on_access(self.access());
    }

    fn open_promotion_settings(&self) -> Result<bool, PluginError> {
        Ok(false)
    }

    /// The hint that asks for it may be ignored, and a portal of version 1 has none.
    fn keeps_off_lock_screen(&self) -> bool {
        false
    }

    fn show(
        &self,
        slot: usize,
        is_first: bool,
        content: &PostedContent<'_>,
        late: LatePost,
    ) -> Result<ShowReply, PluginError> {
        let _user = self.link.enter();
        if self.link.is_late(slot) {
            return Err(failed());
        }
        let priority = if is_first && !self.stacks_posts {
            Priority::Normal
        } else {
            Priority::Low
        };
        let notice = Notice::new(content, priority);
        let mut unanswered = None;
        let outcome = match self.try_post(slot, &notice, &mut unanswered) {
            Some(Ok(())) => Outcome::Shown,
            Some(Err(Failure::NoNotifications | Failure::CannotStart)) => Outcome::NotificationsOff,
            Some(Err(_)) => return Err(failed()),
            None => {
                if let Some(answers) = unanswered.filter(Answers::is_awaited) {
                    wait_for_late(&self.link, slot, answers, late);
                }
                return Err(failed());
            }
        };
        Ok(ShowReply {
            outcome,
            promotion: Promotion::Unsupported,
        })
    }

    fn end(&self, slot: usize) -> Result<Removal, PluginError> {
        self.remove(slot..slot + 1)
    }

    fn end_all(&self) -> Result<Removal, PluginError> {
        self.remove(0..MAX_LIVE_UPDATES)
    }
}

/// Whether `desktop`, the names in `XDG_CURRENT_DESKTOP`, is KDE's Plasma, whose portal
/// (`xdg-desktop-portal-kde` 5.27 to 6.6, `src/notification.cpp`) makes a new notification for
/// every post, also one of a known name, and removes the newest alone. An expired one goes to
/// Plasma's history, out of the portal's reach, unless its priority is low. So there a show first
/// removes the post it replaces, and every post is of low priority, which Plasma still shows.
fn is_plasma(desktop: &str) -> bool {
    let mut names = desktop.split(':');
    names.any(|name| name.eq_ignore_ascii_case("KDE"))
}

/// The app in the names of its notifications: its id, else the program's file name, in characters
/// that every portal and desktop takes as they are, of [`MAX_NAME_BYTES`] bytes at most. Programs
/// that the portal knows by no id would share the names without it, and take each other's away.
fn app_name(app_id: Option<&str>, program: &str) -> String {
    // What Linux adds to the path of a program whose file an update replaced.
    let program = program.strip_suffix(" (deleted)").unwrap_or(program);
    let name = app_id.unwrap_or(program);
    let is_safe = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let safe = name.chars().map(|c| if is_safe(c) { c } else { '_' });
    safe.take(MAX_NAME_BYTES).collect()
}

/// Waits for `time`.
async fn pause(time: Duration) {
    let time_ms = u32::try_from(time.as_micros().div_ceil(1_000)).unwrap_or(u32::MAX);
    within(time_ms, future::pending::<()>()).await;
}

/// The version of the portal's notifications.
async fn version(link: &Link, connection: &Connection) -> Result<u32, Failure> {
    let message = method("org.freedesktop.DBus.Properties", "Get")
        .and_then(|call| call.build(&(NOTIFICATION, "version")));
    let mut answers = Answers::of(connection);
    answers.send(link, message).await?;
    let answer = answers.wait().await?.ok_or(Failure::Failed)?;
    let version = answer.body().deserialize::<OwnedValue>();
    let version = version.ok().and_then(|version| u32::try_from(version).ok());
    version.ok_or(Failure::Failed)
}

/// Waits for the answer of a post on a thread of its own, and tells the engine when it landed, or
/// may have: the portal or the connection went first. When the system starts no thread, or the half
/// closes, nothing tells it: the removals that the failed show has the engine make are the last.
fn wait_for_late(link: &Arc<Link>, slot: usize, mut answers: Answers, late: LatePost) {
    let Some(wait) = LateWait::begin(link, slot) else {
        return;
    };
    let body = move || {
        let has_landed = {
            let link = wait.user.link();
            let connection = answers.connection();
            let answered = async {
                let answered = answers.wait().await;
                !answered.is_err_and(Failure::is_refusal)
            };
            let closed = async {
                link.closed(slot).await;
                false
            };
            zbus::block_on(closed.or(answered).or(drive(&connection)))
        };
        drop(answers);
        if has_landed {
            wait.user.link().land_post(slot);
        }
        // Before the engine is told: its removal fails while the wait goes on.
        drop(wait);
        if has_landed {
            late.landed();
        }
    };
    // A thread that was not started drops `body`, and with it the wait.
    let _ = thread::Builder::new()
        .name(LATE_THREAD.to_owned())
        .spawn(move || caught(body));
}

fn failed() -> PluginError {
    PluginError::Plugin {
        code: HALF_FAILED_CODE,
        message: "the desktop's notifications did not answer".to_owned(),
    }
}
