//! The connection that the half's calls share, and what is known of each slot.
//!
//! There is one while a notification of the half's may be on screen or a call runs. The thread that
//! calls drives it: a `framebind-plugin` thread, or one of the half's own. At the close two calls
//! can use it at once. The last of its users ends it, on its own thread, when nothing is left to
//! remove, the half closed, or it asked for a connection of each call. So it belongs to no thread,
//! and no hook of the half ends one.
//!
//! One lock guards the state. No call, no wake and no drop of a connection runs under it.

use std::any::Any;
use std::array;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use zbus::Connection;

use crate::connection::{Bus, NoConnection, end_connection, open};
use crate::identity::{Registration, app_id, register_as};
use crate::notification::call::Failure;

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

/// The longest a removal is held back once the half closes, counted from the close: less than the
/// 250 ms that its engine waits, with the time that the connection takes.
const CLOSE_REMOVAL_HOLD_MS: u32 = 200;

/// How long after a removal the second one is made, in milliseconds: the time a post that the first
/// one overtook has to arrive. The half waits for it; nothing here does.
pub const SECOND_REMOVAL_MS: u32 = 1_000;

/// How long a half's connection to the portal lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConnectionLife {
    /// While a notification may be on screen, for a half that updates what it shows.
    WhileShown,
    /// For one call, for a half whose notifications stay for long. How old a post is, and that a
    /// second removal is due, is known without a connection.
    PerCall,
}

/// The connection of one half, and the state of each of its `SLOTS` slots, the notifications it can
/// have at once. A slot is a number below that.
pub(super) struct Link<const SLOTS: usize> {
    bus: Bus,
    /// [`REMOVAL_HOLD_MS`], or a test's own.
    hold_ms: u32,
    life: ConnectionLife,
    /// A test's own app id, in the place of the process's.
    test_id: Option<&'static str>,
    /// Drops the payload of a panic that was caught.
    drop_payload: fn(Box<dyn Any + Send>),
    state: Mutex<LinkState<SLOTS>>,
}

struct LinkState<const SLOTS: usize> {
    connection: Option<Connection>,
    /// Connections that take no further call, for the last user to end.
    given_up: Vec<Connection>,
    users: usize,
    /// Whether the portal has a registry for app ids, as it last answered.
    has_registry: Option<bool>,
    slots: [Slot; SLOTS],
    /// When the half closed.
    closed_at: Option<Instant>,
}

#[derive(Default)]
struct Slot {
    /// A post of this run may be on screen.
    may_show: bool,
    /// How many posts began.
    posts: u64,
    post: Post,
    /// A show uses the slot.
    is_in_show: bool,
    /// When its removal was asked for, while the second one is due and no post began since.
    asked_at: Option<Instant>,
    /// That removal was of a post of this run, and not of what an earlier run left alone.
    asked_for_post: bool,
    /// A portal had its removal, or may have, and did not answer. It can hold what an earlier run
    /// left.
    is_removal_lost: bool,
    /// A post that its show gave up on has no answer.
    is_late: bool,
    /// Wakes the thread that waits for that answer.
    waker: Option<Waker>,
}

impl Slot {
    /// Nothing is owed a second removal any more.
    fn forget_removal(&mut self) {
        self.asked_at = None;
        self.asked_for_post = false;
    }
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

impl<const SLOTS: usize> Link<SLOTS> {
    /// A link to `bus` with nothing posted. It connects to nothing.
    ///
    /// A removal is held back until its post is `hold_ms` milliseconds old. `drop_payload` drops the
    /// payload of a panic that is caught here, and does not panic itself.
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

    /// A poisoned lock is taken over: only moves of plain values run under it.
    fn lock(&self) -> MutexGuard<'_, LinkState<SLOTS>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `body`, and gives away the payload of a panic in it.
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

    /// Counts a user of the connection until the value drops.
    pub(super) fn enter(self: &Arc<Self>) -> User<SLOTS> {
        self.lock().users += 1;
        User(Arc::clone(self))
    }

    /// The connection, made when there is none, and whether the portal can know the app on it. For
    /// a [`User`]. It is told the app also on one that is held: a portal that restarted since the
    /// last call takes the half for another app, and answers a removal that reaches nothing as done.
    ///
    /// # Errors
    ///
    /// `NoNotifications` with no bus.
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
            // A call beside this one was faster, and told the portal on its own.
            state.given_up.push(made);
            return Ok((other, is_known));
        }
        state.connection = Some(made.clone());
        Ok((made, is_known))
    }

    /// Tells the portal the app's id, notes whether it has a registry for that, and says whether it
    /// can know the app by now.
    async fn register(&self, connection: &Connection) -> bool {
        let registration = register_as(self.app_id(), connection).await;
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

    /// Whether the portal has a registry for app ids; `None` while no portal said so.
    pub(super) fn has_registry(&self) -> Option<bool> {
        self.lock().has_registry
    }

    /// The connection, when there is one.
    pub(super) fn held_connection(&self) -> Option<Connection> {
        self.lock().connection.clone()
    }

    /// Has the next call make a new connection in place of `connection`.
    pub(super) fn give_up(&self, connection: &Connection) {
        let mut state = self.lock();
        let is_known = |known: &mut Connection| known.unique_name() == connection.unique_name();
        let known = state.connection.take_if(is_known);
        state.given_up.extend(known);
    }

    /// Takes `slot` for a show until the value drops. `None` while another show uses it, or its last
    /// one waits for a late answer: of two posts on their way, only one could have an age.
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

    /// Notes that a post of `slot` is on its way. False once the half closed: its last removal may
    /// be done, and nothing is posted behind that. Under one lock, so that a removal of the close
    /// that does not see this post is never behind it.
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
        slot.forget_removal();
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
        let Some(closed_at) = state.closed_at else {
            return left;
        };
        let at_close = Duration::from_millis(CLOSE_REMOVAL_HOLD_MS.into());
        left.min(at_close.saturating_sub(closed_at.elapsed()))
    }

    /// Whether a post of `slots` may be on screen, which is forgotten until a post begins. A
    /// removal starts with it, so that a post beside it is not forgotten.
    pub(super) fn take_posts(&self, slots: &[usize]) -> TakenPosts<SLOTS> {
        let mut state = self.lock();
        let posts = state.slots.each_ref().map(|slot| slot.posts);
        let mut may_show = [false; SLOTS];
        for slot in slots {
            may_show[*slot] = std::mem::take(&mut state.slots[*slot].may_show);
        }
        TakenPosts { may_show, posts }
    }

    /// Notes again what [`take_posts`](Link::take_posts) took, when the removal failed.
    pub(super) fn restore_posts(&self, taken: &TakenPosts<SLOTS>) {
        for (slot, may_show) in self.lock().slots.iter_mut().zip(taken.may_show) {
            slot.may_show |= may_show;
        }
    }

    /// Notes that a portal had the removal of `slots`, or may have, and that nobody knows what
    /// became of it. It is owed until a portal answers one.
    pub(super) fn note_lost_removal(&self, slots: &[usize]) {
        let mut state = self.lock();
        for slot in slots {
            state.slots[*slot].is_removal_lost = true;
        }
    }

    /// Notes that the portal answered the removal of `slots`, which took `taken`: for each slot that
    /// is owed a second one, how many posts it had. `None` when this was the second of every slot.
    /// One that a post began in meanwhile is owed none.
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
            if slot.asked_at.is_some_and(|asked| asked.elapsed() >= second) {
                slot.forget_removal();
            } else {
                slot.asked_at = Some(Instant::now());
                slot.asked_for_post |= taken.may_show[*at];
                owed[*at] = Some(slot.posts);
            }
        }
        drop(state);
        owed.iter().any(Option::is_some).then_some(owed)
    }

    /// Whether one of `slots` is owed a removal, whatever this run posted: a second one, since a
    /// post that the first one overtook can be on screen, or one in the place of a lost one.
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

    /// The slots of `owed` in which no post began since.
    pub(super) fn unposted(&self, owed: &[Option<u64>; SLOTS]) -> Vec<usize> {
        let state = self.lock();
        let is_owed = |slot: &usize| owed[*slot] == Some(state.slots[*slot].posts);
        (0..SLOTS).filter(is_owed).collect()
    }

    /// Whether a post of `slot` may be on screen.
    pub(super) fn may_show(&self, slot: usize) -> bool {
        self.lock().slots[slot].may_show
    }

    /// Whether the half closed.
    pub(super) fn is_closing(&self) -> bool {
        self.lock().closed_at.is_some()
    }

    /// Whether a post of `slot` can be without its answer: a show uses the slot, or a thread waits
    /// for the answer of one that its show gave up on.
    pub(super) fn is_unanswered(&self, slot: usize) -> bool {
        let slot = &self.lock().slots[slot];
        slot.is_in_show || slot.is_late
    }

    /// The half closes: no show posts from here on, and no wait for a late answer goes on. It waits
    /// for nothing.
    pub(super) fn close(&self) {
        let mut state = self.lock();
        state.closed_at.get_or_insert_with(Instant::now);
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

    /// Takes the connections that nobody needs now that a user left.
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

/// A user of the connection. Its drop can end the connection, which takes 500 ms at most, so it
/// drops on a thread that may block, after all else that used the connection.
pub(super) struct User<const SLOTS: usize>(Arc<Link<SLOTS>>);

impl<const SLOTS: usize> User<SLOTS> {
    /// The link whose connection it uses.
    pub(super) fn link(&self) -> &Link<SLOTS> {
        &self.0
    }
}

impl<const SLOTS: usize> Drop for User<SLOTS> {
    fn drop(&mut self) {
        for connection in self.0.leave() {
            // A panic is a fault under this crate, in `zbus`. The connection drops with it.
            let _ = self.0.caught(|| zbus::block_on(end_connection(connection)));
        }
    }
}

/// What a removal took from the slots.
pub(super) struct TakenPosts<const SLOTS: usize> {
    /// A post of the slot may be on screen.
    pub(super) may_show: [bool; SLOTS],
    /// How many posts each slot had.
    posts: [u64; SLOTS],
}

/// A show's use of its slot.
pub(super) struct ShowTurn<const SLOTS: usize> {
    link: Arc<Link<SLOTS>>,
    slot: usize,
}

impl<const SLOTS: usize> Drop for ShowTurn<SLOTS> {
    fn drop(&mut self) {
        self.link.lock().slots[self.slot].is_in_show = false;
    }
}

/// The one wait for a late answer that `slot` has, until the value drops.
pub(super) struct LateWait<const SLOTS: usize> {
    /// Keeps the connection while the wait goes on.
    pub(super) user: User<SLOTS>,
    slot: usize,
}

impl<const SLOTS: usize> LateWait<SLOTS> {
    /// `None` once the half closes.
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
