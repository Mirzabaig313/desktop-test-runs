//! The connection that a half's calls share, and what is known of each slot.
//!
//! The calling thread drives the connection. Its last user ends it, on its own thread, once no
//! notification may be on screen, the half has closed, or the half asked for one connection per
//! call. A hook of the half never ends one.
//!
//! One lock guards the state. Calls, wakes and drops of a connection run outside it.

use std::any::Any;
use std::array;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use crate::clock::Clock;
use crate::connection::{Bus, Connection, NoConnection, block_on, end_connection, open};
use crate::identity::{Registration, app_id, register_as};
use crate::notification::call::Failure;

#[cfg(test)]
mod tests;

/// How long after a post its removal is held back, in milliseconds, counted from the portal's
/// answer.
///
/// The GTK and the KDE portal close a notification by the number that the notification server gives
/// it. A removal that comes before that number makes them forget the name and closes nothing, and
/// no later removal reaches the post (`fdo_remove_notification` in `xdg-desktop-portal-gtk` 1.15.3,
/// `NotifyByPopup::close` in `knotifications` 6.8.0). The portal does not say when it has the
/// number, so age is the only sign.
pub(super) const REMOVAL_HOLD_MS: u32 = 500;

/// The longest a removal is held back after the close, in milliseconds. It leaves time for the
/// connection within the 250 ms that the half's engine waits.
const CLOSE_REMOVAL_HOLD_MS: u32 = 200;

/// How long after a removal the second one is made, in milliseconds. It gives a post that the first
/// one overtook time to arrive. The half does the waiting.
pub const SECOND_REMOVAL_MS: u32 = 1_000;

/// How long a half's connection to the portal lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConnectionLife {
    /// While a notification may be on screen, for a half that updates what it shows.
    WhileShown,
    /// For one call, for a half whose notifications stay long. The age of a post and a removal that
    /// is due are known without a connection.
    PerCall,
}

pub(super) struct Link<const SLOTS: usize> {
    bus: Bus,
    hold_ms: u32,
    life: ConnectionLife,
    test_id: Option<&'static str>,
    drop_payload: fn(Box<dyn Any + Send>),
    pub(super) clock: Clock,
    state: Mutex<LinkState<SLOTS>>,
}

struct LinkState<const SLOTS: usize> {
    connection: Option<Connection>,
    /// Connections that take no further call. The last user ends them.
    given_up: Vec<Connection>,
    users: usize,
    has_registry: Option<bool>,
    slots: [Slot; SLOTS],
    closed_at: Option<Instant>,
}

#[derive(Default)]
struct Slot {
    may_show: bool,
    posts: u64,
    post: Post,
    is_in_show: bool,
    /// When its removal was asked for. Set while the second one is due and no newer post began.
    asked_at: Option<Instant>,
    /// That removal was for a post of this run, not only for what an earlier run left.
    asked_for_post: bool,
    /// A portal may have the removal and did not answer.
    is_removal_lost: bool,
    is_late: bool,
    waker: Option<Waker>,
}

impl Slot {
    fn forget_removal(&mut self) {
        self.asked_at = None;
        self.asked_for_post = false;
    }
}

#[derive(Clone, Copy, Default)]
enum Post {
    #[default]
    None,
    Sent,
    /// Answered, or given up on, at this time.
    Over(Instant),
}

impl<const SLOTS: usize> Link<SLOTS> {
    pub(super) fn new(
        bus: Bus,
        hold_ms: u32,
        life: ConnectionLife,
        test_id: Option<&'static str>,
        drop_payload: fn(Box<dyn Any + Send>),
    ) -> Link<SLOTS> {
        Link {
            bus,
            hold_ms,
            life,
            test_id,
            drop_payload,
            clock: Clock::default(),
            state: Mutex::new(LinkState {
                connection: None,
                given_up: Vec::new(),
                users: 0,
                has_registry: None,
                slots: array::from_fn(|_| Slot::default()),
                closed_at: None,
            }),
        }
    }

    /// A poisoned lock is safe to use: only plain values change under it.
    fn lock(&self) -> MutexGuard<'_, LinkState<SLOTS>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `body` and catches a panic in it, whose payload goes to `drop_payload`.
    pub(super) fn caught<T>(&self, body: impl FnOnce() -> T) -> Option<T> {
        let body = || {
            #[cfg(test)]
            tests::enter_caught();
            body()
        };
        match catch_unwind(AssertUnwindSafe(body)) {
            Ok(value) => Some(value),
            Err(payload) => {
                (self.drop_payload)(payload);
                None
            }
        }
    }

    pub(super) fn enter(self: &Arc<Self>) -> User<SLOTS> {
        self.lock().users += 1;
        User(Arc::clone(self))
    }

    /// The connection, made when there is none, and whether the portal can know the app on it. The
    /// caller holds a [`User`].
    ///
    /// A held connection is registered again: a portal that restarted would take the half for
    /// another app, and report a removal that reaches nothing as done.
    ///
    /// # Errors
    ///
    /// `NoNotifications` when there is no bus.
    pub(super) async fn connection(&self) -> Result<(Connection, bool), Failure> {
        let known = self.lock().connection.clone();
        if let Some(known) = known {
            let is_known = self.register(&known).await;
            return Ok((known, is_known));
        }
        let made = open(&self.bus).await.map_err(|error| match error {
            NoConnection::NoBus => Failure::NoNotifications,
            NoConnection::Failed => Failure::Failed,
        })?;
        let is_known = self.register(&made).await;
        let mut state = self.lock();
        if let Some(other) = state.connection.clone() {
            // Another call was faster, and has registered its own.
            state.given_up.push(made);
            return Ok((other, is_known));
        }
        state.connection = Some(made.clone());
        Ok((made, is_known))
    }

    /// Registers the app on `connection`. Returns whether the portal can know the app.
    async fn register(&self, connection: &Connection) -> bool {
        let registration = register_as(self.app_id(), connection, &self.clock).await;
        match registration {
            Registration::Answered => self.lock().has_registry = Some(true),
            Registration::NoRegistry => self.lock().has_registry = Some(false),
            _ => {}
        }
        registration != Registration::Unanswered
    }

    pub(super) fn app_id(&self) -> Option<&'static str> {
        self.test_id.or_else(app_id)
    }

    /// Whether the portal has a registry for app ids. `None` until a portal has answered.
    pub(super) fn has_registry(&self) -> Option<bool> {
        self.lock().has_registry
    }

    pub(super) fn held_connection(&self) -> Option<Connection> {
        self.lock().connection.clone()
    }

    pub(super) fn give_up(&self, connection: &Connection) {
        let mut state = self.lock();
        let is_known = |known: &mut Connection| known.unique_name() == connection.unique_name();
        let known = state.connection.take_if(is_known);
        state.given_up.extend(known);
    }

    /// Takes `slot` for a show until the value drops. `None` while another show uses it or a late
    /// answer is due: only one post on its way can have an age.
    pub(super) fn begin_show(self: &Arc<Self>, slot: usize) -> Option<ShowTurn<SLOTS>> {
        let mut state = self.lock();
        let used = &mut state.slots[slot];
        if used.is_in_show || used.is_late {
            return None;
        }
        used.is_in_show = true;
        drop(state);
        Some(ShowTurn {
            link: Arc::clone(self),
            slot,
        })
    }

    /// Notes that a post of `slot` is on its way. False once the half has closed. The check and the
    /// note share one lock, so a post that a removal of the close does not see is never sent after
    /// it.
    pub(super) fn begin_post(&self, slot: usize) -> bool {
        let mut state = self.lock();
        if state.closed_at.is_some() {
            return false;
        }
        let slot = &mut state.slots[slot];
        slot.may_show = true;
        slot.posts += 1;
        slot.forget_removal();
        slot.post = Post::Sent;
        true
    }

    pub(super) fn end_post(&self, slot: usize) {
        let slot = &mut self.lock().slots[slot];
        if matches!(slot.post, Post::Sent) {
            slot.post = Post::Over(self.clock.now());
        }
    }

    pub(super) fn land_post(&self, slot: usize) {
        let slot = &mut self.lock().slots[slot];
        slot.may_show = true;
        slot.forget_removal();
        slot.post = Post::Over(self.clock.now());
    }

    fn age_of(&self, at: Instant) -> Duration {
        self.clock.now().saturating_duration_since(at)
    }

    /// How much longer the removal of `slot` is held back.
    pub(super) fn removal_hold(&self, slot: usize) -> Duration {
        let state = self.lock();
        let hold = Duration::from_millis(self.hold_ms.into());
        let left = match state.slots[slot].post {
            Post::None => Duration::ZERO,
            Post::Sent => hold,
            Post::Over(at) => hold.saturating_sub(self.age_of(at)),
        };
        let Some(closed_at) = state.closed_at else {
            return left;
        };
        let at_close = Duration::from_millis(CLOSE_REMOVAL_HOLD_MS.into());
        left.min(at_close.saturating_sub(self.age_of(closed_at)))
    }

    /// Takes and clears whether a post of `slots` may be on screen. Called before a removal is
    /// sent, so that a post made meanwhile is still counted.
    pub(super) fn take_posts(&self, slots: &[usize]) -> TakenPosts<SLOTS> {
        let mut state = self.lock();
        let posts = state.slots.each_ref().map(|slot| slot.posts);
        let mut may_show = [false; SLOTS];
        for slot in slots {
            may_show[*slot] = std::mem::take(&mut state.slots[*slot].may_show);
        }
        TakenPosts { may_show, posts }
    }

    pub(super) fn restore_posts(&self, taken: &TakenPosts<SLOTS>) {
        for (slot, may_show) in self.lock().slots.iter_mut().zip(taken.may_show) {
            slot.may_show |= may_show;
        }
    }

    /// Notes that a portal may have the removal of `slots`, with an unknown result. It stays owed
    /// until a portal answers one.
    pub(super) fn note_lost_removal(&self, slots: &[usize]) {
        let mut state = self.lock();
        for slot in slots {
            state.slots[*slot].is_removal_lost = true;
        }
    }

    /// Notes that the portal answered the removal of `slots`. Returns the post count of each slot
    /// that is owed a second removal, or `None` when none is. A slot with a newer post is owed
    /// none.
    pub(super) fn note_removal(
        &self,
        slots: &[usize],
        taken: &TakenPosts<SLOTS>,
    ) -> Option<[Option<u64>; SLOTS]> {
        let second = Duration::from_millis(SECOND_REMOVAL_MS.into());
        let mut owed = [None; SLOTS];
        let mut state = self.lock();
        for at in slots {
            let slot = &mut state.slots[*at];
            slot.is_removal_lost = false;
            if slot.posts != taken.posts[*at] {
                continue;
            }
            if slot
                .asked_at
                .is_some_and(|asked| self.age_of(asked) >= second)
            {
                slot.forget_removal();
            } else {
                slot.asked_at = Some(self.clock.now());
                slot.asked_for_post |= taken.may_show[*at];
                owed[*at] = Some(slot.posts);
            }
        }
        drop(state);
        owed.iter().any(Option::is_some).then_some(owed)
    }

    pub(super) fn owes_removal(&self, slots: &[usize]) -> bool {
        let state = self.lock();
        slots.iter().any(|slot| {
            let slot = &state.slots[*slot];
            slot.asked_at.is_some() || slot.is_removal_lost
        })
    }

    /// Whether `slot` is owed a second removal for a post of this run, which can be on screen.
    pub(super) fn owes_second_of_post(&self, slot: usize) -> bool {
        self.lock().slots[slot].asked_for_post
    }

    pub(super) fn unposted(&self, owed: &[Option<u64>; SLOTS]) -> Vec<usize> {
        let state = self.lock();
        let is_owed = |slot: &usize| owed[*slot] == Some(state.slots[*slot].posts);
        (0..SLOTS).filter(is_owed).collect()
    }

    pub(super) fn may_show(&self, slot: usize) -> bool {
        self.lock().slots[slot].may_show
    }

    pub(super) fn is_closing(&self) -> bool {
        self.lock().closed_at.is_some()
    }

    pub(super) fn is_unanswered(&self, slot: usize) -> bool {
        let slot = &self.lock().slots[slot];
        slot.is_in_show || slot.is_late
    }

    /// Closes the half: no show posts any more, and waits for late answers end. It does not block.
    pub(super) fn close(&self) {
        let mut state = self.lock();
        state.closed_at.get_or_insert_with(|| self.clock.now());
        let wakers = state.slots.each_mut().map(|slot| slot.waker.take());
        drop(state);
        for waker in wakers.into_iter().flatten() {
            waker.wake();
        }
    }

    /// Ready once the half closes. Only the thread of `slot`'s late answer may wait here.
    pub(super) async fn closed(&self, slot: usize) {
        std::future::poll_fn(|cx| {
            let mut state = self.lock();
            if state.closed_at.is_some() {
                return Poll::Ready(());
            }
            let replaced = state.slots[slot].waker.replace(cx.waker().clone());
            drop(state);
            drop(replaced);
            Poll::Pending
        })
        .await;
    }

    fn leave(&self) -> Vec<Connection> {
        let mut state = self.lock();
        state.users -= 1;
        if state.users > 0 {
            return Vec::new();
        }
        let mut ended = std::mem::take(&mut state.given_up);
        let is_kept = match self.life {
            ConnectionLife::WhileShown => state.slots.iter().any(|slot| slot.may_show),
            ConnectionLife::PerCall => false,
        };
        if state.closed_at.is_some() || !is_kept {
            ended.extend(state.connection.take());
        }
        ended
    }
}

/// A user of the connection. Its drop can end the connection and block for 500 ms, so drop it on a
/// thread that may block, after everything else that used the connection.
pub(super) struct User<const SLOTS: usize>(Arc<Link<SLOTS>>);

impl<const SLOTS: usize> User<SLOTS> {
    pub(super) fn link(&self) -> &Link<SLOTS> {
        &self.0
    }
}

impl<const SLOTS: usize> Drop for User<SLOTS> {
    fn drop(&mut self) {
        for connection in self.0.leave() {
            let _ = self.0.caught(|| block_on(end_connection(connection)));
        }
    }
}

pub(super) struct TakenPosts<const SLOTS: usize> {
    pub(super) may_show: [bool; SLOTS],
    posts: [u64; SLOTS],
}

pub(super) struct ShowTurn<const SLOTS: usize> {
    link: Arc<Link<SLOTS>>,
    slot: usize,
}

impl<const SLOTS: usize> Drop for ShowTurn<SLOTS> {
    fn drop(&mut self) {
        self.link.lock().slots[self.slot].is_in_show = false;
    }
}

pub(super) struct LateWait<const SLOTS: usize> {
    /// Keeps the connection open while the wait goes on.
    pub(super) user: User<SLOTS>,
    slot: usize,
}

impl<const SLOTS: usize> LateWait<SLOTS> {
    pub(super) fn begin(link: &Arc<Link<SLOTS>>, slot: usize) -> Option<LateWait<SLOTS>> {
        let user = link.enter();
        let mut state = link.lock();
        if state.closed_at.is_some() {
            return None;
        }
        state.slots[slot].is_late = true;
        drop(state);
        Some(LateWait { user, slot })
    }
}

impl<const SLOTS: usize> Drop for LateWait<SLOTS> {
    fn drop(&mut self) {
        let mut state = self.user.link().lock();
        let slot = &mut state.slots[self.slot];
        slot.is_late = false;
        let waker = slot.waker.take();
        drop(state);
        drop(waker);
    }
}
