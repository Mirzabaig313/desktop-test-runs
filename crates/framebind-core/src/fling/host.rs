//! Flings the host runs with its platform's own scroller.

use std::marker::PhantomData;

use super::host_flings;
use crate::animation::{Key, clock};
use crate::reactive::{on_cleanup, owner_disposed};
use crate::text_input::outbox;

/// How many flings the host runs at once. Beyond it [`HostFling::start`] returns false, and the
/// caller runs its own curve.
pub const MAX_HOST_FLINGS: usize = 8;

/// A [`FlingId`] is a generation above a slot index of this many bits.
pub(super) const SLOT_BITS: u32 = 3;
const _: () = assert!(MAX_HOST_FLINGS == 1 << SLOT_BITS);
/// Every id is below this, so it is exact in the `f32` array the Android host reports with.
const ID_LIMIT: u32 = 1 << 24;
/// Generations run from 1 to one below this, then wrap to 1.
pub(super) const GENERATIONS: u32 = ID_LIMIT >> SLOT_BITS;

/// The axis a host-run fling moves along. A platform may tune the two differently.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlingAxis {
    /// Along x.
    Horizontal,
    /// Along y.
    Vertical,
}

/// Names one host-run fling between the app and the host. Always below 2^24, so it is exact in an
/// `f32`. An id is reused only after 2^21 − 1 flings in the same slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FlingId(u32);

impl FlingId {
    /// The id numbered `raw`, or `None` at 2^24 or above. The id may name no running fling, and a
    /// report for it is then ignored.
    #[must_use]
    pub const fn new(raw: u32) -> Option<FlingId> {
        if raw < ID_LIMIT {
            Some(FlingId(raw))
        } else {
            None
        }
    }

    /// Its number, below 2^24.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    pub(super) fn of(slot: usize, generation: u32) -> FlingId {
        FlingId((generation << SLOT_BITS) | slot as u32)
    }

    pub(super) fn slot(self) -> usize {
        (self.0 & ((1 << SLOT_BITS) - 1)) as usize
    }

    pub(super) fn generation(self) -> u32 {
        self.0 >> SLOT_BITS
    }
}

/// Where a host-run fling is. Treat a state you do not know like [`FlingState::Dropped`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlingState {
    /// Still moving.
    Moving,
    /// The host's scroller came to rest, and `travelled` is final.
    Finished,
    /// It ended before coming to rest: the host dropped it or stopped answering, the app went to
    /// the background, or the display density changed.
    ///
    /// `travelled` is the last reported value, which a follower that moved on between reports has
    /// already passed. End where the content shows, and do not move to `travelled`.
    Dropped,
}

/// Where a host-run fling was at one frame ([`HostFling::sample`]). Build one with
/// [`FlingSample::new`] to test a follower.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FlingSample {
    /// Distance since the start in dp. Never negative and never decreasing. The caller applies the
    /// direction. See [`FlingState::Dropped`] for its last value.
    pub travelled: f32,
    /// The speed in dp/s, never negative.
    pub speed: f32,
    /// The frame time of the sample, in ns on the frame clock. Never decreasing.
    pub time_ns: i64,
    /// Whether the fling still moves.
    pub state: FlingState,
}

impl FlingSample {
    /// A sample with the values as given.
    #[must_use]
    pub const fn new(travelled: f32, speed: f32, time_ns: i64, state: FlingState) -> FlingSample {
        FlingSample {
            travelled,
            speed,
            time_ns,
            state,
        }
    }
}

/// A fling run by the host's platform scroller, for a scroll view under
/// [`FlingCurve::Host`](super::FlingCurve::Host). Make one with [`host_fling`] while building the
/// view, start it at each release and read [`HostFling::sample`] every frame from a
/// [`ticker`](crate::ticker).
///
/// `Copy`. When the scope that made it is disposed, a running fling is stopped. It asks for no
/// frames itself. Panics when used inside another runtime than the one that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostFling {
    key: Key,
    _marker: PhantomData<*const ()>,
}

/// Makes a [`HostFling`] owned by the current scope, or by the runtime when there is none.
///
/// # Panics
///
/// Outside [`Runtime::enter`](crate::Runtime::enter).
pub fn host_fling() -> HostFling {
    if owner_disposed() {
        return HostFling::new(Key::DEAD);
    }
    let key = host_flings().add_handle();
    on_cleanup(move || host_flings().drop_handle(key, &outbox()));
    HostFling::new(key)
}

impl HostFling {
    fn new(key: Key) -> HostFling {
        HostFling {
            key,
            _marker: PhantomData,
        }
    }

    /// Asks the host to run a fling at `speed` dp/s along `axis`. `speed` must be finite and above
    /// 0. The caller keeps the direction.
    ///
    /// Returns false, with nothing queued, unless [`Env::fling`](crate::Env::fling) says
    /// [`FlingCurve::Host`](super::FlingCurve::Host), the app is in the foreground and fewer than
    /// [`MAX_HOST_FLINGS`] run. The caller then runs its own curve. False for a dead handle too.
    ///
    /// In any case a fling this handle was running is stopped first and its last sample forgotten.
    ///
    /// The fling counts from the time of the event or frame being handled, or else from the next
    /// frame (see [`HostFling::start_time_ns`]).
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    #[must_use = "false means the caller must run its own curve"]
    pub fn start(self, speed: f32, axis: FlingAxis) -> bool {
        let now = clock().dispatch_ns();
        host_flings().start(self.key, speed, axis, now, &outbox())
    }

    /// The host's latest report, or the final one of a fling that ended, until this handle starts
    /// or stops again. `None` before the first report, after a stop and on a dead handle.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn sample(self) -> Option<FlingSample> {
        host_flings().sample(self.key)
    }

    /// Stops the running fling where it is and forgets the last sample. The caller keeps the
    /// position it shows. Queues nothing when no fling runs.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn stop(self) {
        host_flings().stop(self.key, &outbox());
    }

    /// Whether a fling of this handle runs.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn is_running(self) -> bool {
        host_flings().is_running(self.key)
    }

    /// The time the current or last fling counts from, in ns on the frame clock. For a fling
    /// started outside a frame or an event it is `None` until the next frame. `None` also after a
    /// stop and on a dead handle.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn start_time_ns(self) -> Option<i64> {
        host_flings().start_time_ns(self.key)
    }
}
