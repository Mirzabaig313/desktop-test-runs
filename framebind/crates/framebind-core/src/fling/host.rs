//! Flings the host runs with its platform's own scroller: the handle a scroll view holds
//! ([`HostFling`]), the ids that name them to the host, and the samples it reports.

use std::marker::PhantomData;

use super::host_flings;
use crate::animation::{Key, clock};
use crate::reactive::{on_cleanup, owner_disposed};
use crate::text_input::outbox;

/// How many flings the host runs at once: a [`HostFling::start`] while this many run returns
/// false, and the caller runs its in-framework curve instead. Eight covers a horizontal strip
/// and its list flinging at once with room to spare.
pub const MAX_HOST_FLINGS: usize = 8;

/// A [`FlingId`] is a generation above a slot index of this many bits ([`MAX_HOST_FLINGS`]
/// slots).
pub(super) const SLOT_BITS: u32 = 3;
const _: () = assert!(MAX_HOST_FLINGS == 1 << SLOT_BITS);
/// Every id is below this, so it is exact in an `f32` (the Android host's report array).
const ID_LIMIT: u32 = 1 << 24;
/// A slot's generations run from 1 to one below this, then wrap to 1; 0 is never issued.
pub(super) const GENERATIONS: u32 = ID_LIMIT >> SLOT_BITS;

/// The axis a host-run fling moves along. A platform may tune the two differently (one phone
/// tested tunes only vertical flings), so the host runs each along its own axis. Exhaustive on
/// purpose, as the host-facing enums are (D-PROC-14): it travels in
/// [`PlatformRequest::FlingStart`](crate::PlatformRequest::FlingStart), so a host fails to
/// compile on a new axis and must handle it.
///
/// Exhaustive: a new variant may come in any release ([what is promised](crate#what-is-promised)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlingAxis {
    /// Along x: a horizontal scroll view.
    Horizontal,
    /// Along y: a vertical scroll view.
    Vertical,
}

/// Names one host-run fling between the app and the host: in
/// [`PlatformRequest::FlingStart`](crate::PlatformRequest::FlingStart) and
/// [`PlatformRequest::FlingStop`](crate::PlatformRequest::FlingStop), and in
/// [`App::report_fling`](crate::App::report_fling). Always below 2^24, so it is exact in an
/// `f32`. A slot has 2^21 − 1 generations, so an id comes back for a later fling only after
/// that many more flings have run in its slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FlingId(u32);

impl FlingId {
    /// The id numbered `raw`, as a host read it back from its own array; `None` at 2^24 or
    /// above, which no id reaches. A number no running fling holds is still an id: a report for
    /// it is ignored.
    #[must_use]
    pub const fn new(raw: u32) -> Option<FlingId> {
        if raw < ID_LIMIT {
            Some(FlingId(raw))
        } else {
            None
        }
    }

    /// Its number, below 2^24, for the host to carry.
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

/// Where a host-run fling is, as of a [`FlingSample`]. More states may come, so a `match` on
/// it outside this crate needs a wildcard arm: a follower treats a state it does not know as
/// [`FlingState::Dropped`] (it ends the motion where it shows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FlingState {
    /// Still moving: more reports follow.
    Moving,
    /// The host's scroller came to rest: `travelled` is final. No more reports follow.
    Finished,
    /// It ended where it was before coming to rest: the host dropped it, the host stopped
    /// answering (the watchdog), or the app went to the background or the density changed
    /// ([`App::drop_host_flings`](crate::App::drop_host_flings)). The content stays where it
    /// shows. No more reports follow.
    ///
    /// A `Dropped` the app makes (the watchdog, the background, the density) keeps the last
    /// reported `travelled`, which a follower that moved on between reports has already
    /// passed: end where shown, do not move to `travelled`.
    Dropped,
}

/// Where a host-run fling was at one frame, as the host reported it
/// ([`HostFling::sample`]).
///
/// More fields may come, so outside this crate it is built with [`FlingSample::new`] (a
/// scroll view's tests feed samples to its physics this way); the fields stay readable.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FlingSample {
    /// dp travelled since the start, along the fling's axis, forwards: never negative, and
    /// never less than an earlier sample of the same fling. The caller applies the direction.
    /// On a [`FlingState::Dropped`] the app made it is the last reported value, not where the
    /// content shows (see there).
    pub travelled: f32,
    /// The speed now, in dp/s; never negative.
    pub speed: f32,
    /// The frame time the sample is for, in ns on the frame clock; never less than an earlier
    /// sample's of the same fling. For a fling the app dropped (the watchdog,
    /// [`App::drop_host_flings`](crate::App::drop_host_flings)) the frame it was dropped in, or
    /// the last frame's time when it was dropped between frames.
    pub time_ns: i64,
    /// Moving, finished or dropped.
    pub state: FlingState,
}

impl FlingSample {
    /// A sample of `travelled` dp at `speed` dp/s, for the frame at `time_ns`, in `state`. The
    /// values are kept as given.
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

/// A fling run by the host's platform scroller (D-ANIM-06), for a scroll view under
/// [`FlingCurve::Host`](super::FlingCurve::Host): made once at build with [`host_fling`],
/// started at each release, followed every frame through [`HostFling::sample`] from the view's
/// [`ticker`](crate::ticker).
///
/// `Copy`; it dies with the scope that made it, and a fling it was running is stopped then
/// ([`PlatformRequest::FlingStop`](crate::PlatformRequest::FlingStop)). It asks for no frame by
/// itself: the frames come from the ticker that follows it, so a fling nothing follows is
/// counted by the watchdog only in frames something else asks for. Like
/// every handle, it panics when used inside another runtime than the one that made it.
///
/// Its fling's position comes from the host's clock, not only from frame and event times: a
/// late frame shows where the platform's scroller is by then, as a platform list does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostFling {
    key: Key,
    _marker: PhantomData<*const ()>,
}

/// A host-fling handle owned by the current scope (see [`HostFling`]). Made with no current
/// scope, it lives as long as the runtime.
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

    /// Asks the host to run a fling at `speed` dp/s (finite, above 0; the caller keeps the
    /// direction) along `axis`, and returns whether it asked: true only while
    /// [`Env::fling`](crate::Env::fling) says [`FlingCurve::Host`](super::FlingCurve::Host),
    /// the app is in the foreground ([`Env::foreground`](crate::Env::foreground)), both read
    /// untracked, and fewer than [`MAX_HOST_FLINGS`] run. Then a
    /// [`PlatformRequest::FlingStart`](crate::PlatformRequest::FlingStart) is queued, the fling
    /// [runs](HostFling::is_running), and the host reports it before each frame. False: nothing
    /// is queued, and the caller runs its in-framework curve. In the background no fling
    /// starts: the platform's scroller would run on there, unseen (a host draws one frame on
    /// its way there, where a bounce's throw-back could start one).
    ///
    /// A fling this handle was running is stopped first, whatever this returns (a new motion
    /// replaces it either way), and its last sample is forgotten.
    ///
    /// The fling counts from the time of what is being handled, as a [`Ticker`](crate::Ticker)
    /// does ([`HostFling::start_time_ns`]): the event's in an
    /// [`App::pointer`](crate::App::pointer) handler, the frame's inside a frame; anywhere else,
    /// from the next frame. Does nothing on a dead handle (false).
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    #[must_use = "false means the caller must run its own curve"]
    pub fn start(self, speed: f32, axis: FlingAxis) -> bool {
        let now = clock().dispatch_ns();
        host_flings().start(self.key, speed, axis, now, &outbox())
    }

    /// The host's latest report on the running fling, or the final one (state
    /// [`FlingState::Finished`] or [`FlingState::Dropped`]) of the fling that ended, kept until
    /// this handle starts or stops again. `None` before the first report, after a stop, and on
    /// a dead handle. Copies a value: no heap.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn sample(self) -> Option<FlingSample> {
        host_flings().sample(self.key)
    }

    /// Stops the running fling where it is: a [`PlatformRequest::FlingStop`](crate::PlatformRequest::FlingStop) is queued, once,
    /// and its reports are ignored from now on. The caller keeps the position it shows. Also
    /// forgets the last sample. Queues nothing when no fling runs (one that finished or was
    /// dropped needs no stop).
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn stop(self) {
        host_flings().stop(self.key, &outbox());
    }

    /// Whether a fling of this handle runs: started, and not finished, dropped or stopped.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn is_running(self) -> bool {
        host_flings().is_running(self.key)
    }

    /// The time the current (or last ended) fling counts from, in ns on the frame clock: the
    /// event's or frame's time it started in (see [`HostFling::start`]). One started elsewhere
    /// has `None` until the next frame begins, then that frame's time. `None` too after a stop
    /// and on a dead handle. A scroll view uses it with the start speed as the first point of
    /// its fling, before the first report.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn start_time_ns(self) -> Option<i64> {
        host_flings().start_time_ns(self.key)
    }
}
