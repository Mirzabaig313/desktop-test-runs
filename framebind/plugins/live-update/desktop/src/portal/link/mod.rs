//! The connection that the half's calls share, and what is known of each slot.
//!
//! There is one while a notification of the half's may be on screen or a call runs. The thread that
//! calls drives it: a `framebind-plugin` thread, `framebind-live-pace`, or `framebind-live-late`.
//! At the close two calls can use it at once. The last of its users ends it, on its own thread,
//! when nothing is left to remove or the half closed. So it belongs to no thread, none is held at
//! rest, and no hook of the half ends one.
//!
//! One lock guards the state. No call, no wake and no drop of a connection runs under it.

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use framebind_plugin_live_update::MAX_LIVE_UPDATES;
use framebind_portal::{Bus, connect, end_connection, register};
use framebind_text::unwind::drop_panic_payload;
use zbus::Connection;

#[cfg(test)]
mod tests;

/// How long after a post its removal is held back, in milliseconds.
///
/// The GTK and the KDE portal close a notification by the number that the notification server
/// answers to its post. A removal before that answer makes them forget the name and closes nothing
/// (`fdo_remove_notification` in `xdg-desktop-portal-gtk` 1.15.3; `NotifyByPopup::close` in
/// `knotifications` 6.8.0), and no later one reaches the post. The portal tells no app when it has
/// the number or what is on screen, so age is the one sign there is. It is counted from the
/// portal's answer.
pub(super) const REMOVAL_HOLD_MS: u32 = 500;

/// The same once the half closes, where the engine waits 250 ms for the removal.
const CLOSE_REMOVAL_HOLD_MS: u32 = 200;

pub(super) struct Link {
    bus: Bus,
    /// [`REMOVAL_HOLD_MS`], or a test's own.
    hold_ms: u32,
    state: Mutex<LinkState>,
}

#[derive(Default)]
struct LinkState {
    connection: Option<Connection>,
    /// Connections that take no further call, for the last user to end.
    given_up: Vec<Connection>,
    users: usize,
    slots: [Slot; MAX_LIVE_UPDATES],
    is_closing: bool,
}

#[derive(Default)]
struct Slot {
    /// A post of this run may be on screen.
    may_show: bool,
    post: Post,
    /// A post that its show gave up on has no answer.
    is_late: bool,
    /// Wakes the thread that waits for that answer.
    waker: Option<Waker>,
}

/// The slot's newest post, on screen or not.
#[derive(Clone, Copy, Default)]
enum Post {
    #[default]
    None,
    /// On its way.
    Sent,
    /// Answered, or given up on, at this time.
    Over(Instant),
}

impl Link {
    pub(super) fn new(bus: Bus, hold_ms: u32) -> Link {
        Link {
            bus,
            hold_ms,
            state: Mutex::default(),
        }
    }

    /// A poisoned lock is taken over: only moves of plain values run under it.
    fn lock(&self) -> MutexGuard<'_, LinkState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts a user of the connection until the value drops.
    pub(super) fn enter(self: &Arc<Self>) -> User {
        self.lock().users += 1;
        User(Arc::clone(self))
    }

    /// The connection, made when there is none; `None` with no bus. For a [`User`]. The portal
    /// knows the app on it, also one that restarted since the last call: that one takes the half
    /// for another app, and answers a removal that reaches nothing as done.
    pub(super) async fn connection(&self) -> Option<Connection> {
        let known = self.lock().connection.clone();
        if let Some(known) = known {
            register(&known).await;
            return Some(known);
        }
        let made = connect(&self.bus).await?;
        let mut state = self.lock();
        if let Some(other) = state.connection.clone() {
            // A call beside this one was faster.
            state.given_up.push(made);
            return Some(other);
        }
        state.connection = Some(made.clone());
        Some(made)
    }

    /// Has the next call make a new connection in place of `connection`.
    pub(super) fn give_up(&self, connection: &Connection) {
        let mut state = self.lock();
        let is_known = |known: &mut Connection| known.unique_name() == connection.unique_name();
        let known = state.connection.take_if(is_known);
        state.given_up.extend(known);
    }

    /// Notes that a post of `slot` is on its way.
    pub(super) fn begin_post(&self, slot: usize) {
        let slot = &mut self.lock().slots[slot];
        slot.may_show = true;
        slot.post = Post::Sent;
    }

    /// Notes that the post of `slot` was answered, or that nobody waits for its answer.
    pub(super) fn end_post(&self, slot: usize) {
        let slot = &mut self.lock().slots[slot];
        if matches!(slot.post, Post::Sent) {
            slot.post = Post::Over(Instant::now());
        }
    }

    /// Notes that a post which its show gave up on landed.
    pub(super) fn land_post(&self, slot: usize) {
        let slot = &mut self.lock().slots[slot];
        slot.may_show = true;
        slot.post = Post::Over(Instant::now());
    }

    /// How long the removal of `slot` is held back now.
    pub(super) fn removal_hold(&self, slot: usize) -> Duration {
        let state = self.lock();
        let hold = Duration::from_millis(self.hold_ms.into());
        let left = match state.slots[slot].post {
            Post::None => Duration::ZERO,
            Post::Sent => hold,
            Post::Over(at) => hold.saturating_sub(at.elapsed()),
        };
        if state.is_closing {
            return left.min(Duration::from_millis(CLOSE_REMOVAL_HOLD_MS.into()));
        }
        left
    }

    /// Whether a post of `slots` may be on screen, which is forgotten until a post begins. A
    /// removal starts with it, so that a post beside it is not forgotten.
    pub(super) fn take_posts(&self, slots: Range<usize>) -> [bool; MAX_LIVE_UPDATES] {
        let mut taken = [false; MAX_LIVE_UPDATES];
        let mut state = self.lock();
        for slot in slots {
            taken[slot] = std::mem::take(&mut state.slots[slot].may_show);
        }
        taken
    }

    /// Notes again what [`take_posts`](Link::take_posts) took, when the removal failed.
    pub(super) fn restore_posts(&self, taken: [bool; MAX_LIVE_UPDATES]) {
        for (slot, may_show) in self.lock().slots.iter_mut().zip(taken) {
            slot.may_show |= may_show;
        }
    }

    pub(super) fn may_show(&self, slot: usize) -> bool {
        self.lock().slots[slot].may_show
    }

    pub(super) fn is_closing(&self) -> bool {
        self.lock().is_closing
    }

    pub(super) fn is_late(&self, slot: usize) -> bool {
        self.lock().slots[slot].is_late
    }

    /// The half closes: no show posts from here on, and no wait for a late answer goes on. It waits
    /// for nothing.
    pub(super) fn close(&self) {
        let mut state = self.lock();
        state.is_closing = true;
        let wakers = state.slots.each_mut().map(|slot| slot.waker.take());
        drop(state);
        for waker in wakers.into_iter().flatten() {
            waker.wake();
        }
    }

    /// Ready once the half closes. For the thread of `slot`'s late answer alone.
    pub(super) async fn closed(&self, slot: usize) {
        std::future::poll_fn(|cx| {
            let mut state = self.lock();
            if state.is_closing {
                return Poll::Ready(());
            }
            let replaced = state.slots[slot].waker.replace(cx.waker().clone());
            drop(state);
            drop(replaced);
            Poll::Pending
        })
        .await;
    }

    /// Takes the connections that nobody needs now that a user left.
    fn leave(&self) -> Vec<Connection> {
        let mut state = self.lock();
        state.users -= 1;
        if state.users > 0 {
            return Vec::new();
        }
        let mut ended = std::mem::take(&mut state.given_up);
        if state.is_closing || !state.slots.iter().any(|slot| slot.may_show) {
            ended.extend(state.connection.take());
        }
        ended
    }
}

/// A user of the connection. Its drop can end the connection, which takes 500 ms at most, so it
/// drops on a thread that may block, after all else that used the connection.
pub(super) struct User(Arc<Link>);

impl User {
    pub(super) fn link(&self) -> &Link {
        &self.0
    }
}

impl Drop for User {
    fn drop(&mut self) {
        for connection in self.0.leave() {
            // A panic is a fault under this crate, in `zbus`. The connection drops with it.
            let _ = caught(|| zbus::block_on(end_connection(connection)));
        }
    }
}

/// The one wait for a late answer that `slot` has, until the value drops.
pub(super) struct LateWait {
    pub(super) user: User,
    slot: usize,
}

impl LateWait {
    /// `None` once the half closes.
    pub(super) fn begin(link: &Arc<Link>, slot: usize) -> Option<LateWait> {
        let user = link.enter();
        let mut state = link.lock();
        if state.is_closing {
            return None;
        }
        state.slots[slot].is_late = true;
        drop(state);
        Some(LateWait { user, slot })
    }
}

impl Drop for LateWait {
    fn drop(&mut self) {
        let mut state = self.user.link().lock();
        let slot = &mut state.slots[self.slot];
        slot.is_late = false;
        let waker = slot.waker.take();
        drop(state);
        drop(waker);
    }
}

/// Runs `body`, and drops the payload of a panic in it (guideline 53).
pub(super) fn caught<T>(body: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => Some(value),
        Err(payload) => {
            drop_panic_payload(payload);
            None
        }
    }
}
