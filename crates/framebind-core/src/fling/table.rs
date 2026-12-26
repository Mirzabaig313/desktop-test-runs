//! The host flings of one runtime: a record per [`HostFling`](super::HostFling) handle, the fixed slots of the
//! flings the host runs, their reports, and the watchdog.

use std::cell::RefCell;
use std::rc::Rc;

use super::host::{GENERATIONS, MAX_HOST_FLINGS};
use super::{FlingAxis, FlingConfig, FlingCurve, FlingId, FlingSample, FlingState};
use crate::animation::{Key, Slots};
use crate::reactive::{Signal, current_runtime_id, extension};
use crate::text_input::{Outbox, PlatformRequest};

/// A running host fling with no report for this many frames in a row is dropped (the
/// watchdog): a host that claims [`FlingCurve::Host`] and never answers stops the content after
/// three frames instead of having its frames asked for for ever. Frames are counted, not time,
/// so one late frame does not trip it.
const MISSED_REPORTS: u32 = 3;

/// The current runtime's host flings.
pub(crate) fn host_flings() -> Rc<HostFlings> {
    extension::<HostFlings>()
}

/// The host flings of one runtime: a handle per [`HostFling`](super::HostFling) (as many as were made) and
/// [`MAX_HOST_FLINGS`] slots, one per fling the host runs. Borrowed only briefly; no user code
/// runs and no signal is written while it is.
pub(crate) struct HostFlings {
    state: RefCell<State>,
}

struct State {
    /// [`Env::fling`](crate::Env::fling), registered by the app; `None` in a runtime with no
    /// app, where no fling starts.
    config: Option<Signal<FlingConfig>>,
    /// [`Env::foreground`](crate::Env::foreground), registered with `config`.
    foreground: Option<Signal<bool>>,
    handles: Slots<Handle>,
    slots: [Slot; MAX_HOST_FLINGS],
}

/// One fling the host may run.
#[derive(Clone, Copy)]
struct Slot {
    /// The generation of the id its next (or current) fling has.
    generation: u32,
    /// The handle whose fling runs here; `None`: free.
    owner: Option<Key>,
    /// A report came since the last frame began.
    reported: bool,
    /// Frames in a row with no report.
    missed: u32,
}

impl Slot {
    const FREE: Slot = Slot {
        generation: 1,
        owner: None,
        reported: false,
        missed: 0,
    };
}

/// What a [`HostFling`](super::HostFling) knows of its fling.
#[derive(Default)]
struct Handle {
    /// The fling the host runs for it.
    running: Option<FlingId>,
    /// The latest report, or the final sample of the fling that ended.
    sample: Option<FlingSample>,
    start_speed: f32,
    start_ns: Option<i64>,
}

impl Default for HostFlings {
    /// The current runtime's: its handles carry that runtime's id.
    fn default() -> Self {
        HostFlings {
            state: RefCell::new(State {
                config: None,
                foreground: None,
                handles: Slots::new(current_runtime_id()),
                slots: [Slot::FREE; MAX_HOST_FLINGS],
            }),
        }
    }
}

impl HostFlings {
    /// Starts reading the curve from `config` ([`Env::fling`](crate::Env::fling)) and whether
    /// the app is in front from `foreground` ([`Env::foreground`](crate::Env::foreground)).
    pub(crate) fn set_env(&self, config: Signal<FlingConfig>, foreground: Signal<bool>) {
        let mut state = self.state.borrow_mut();
        state.config = Some(config);
        state.foreground = Some(foreground);
    }

    /// A record for a new [`HostFling`](super::HostFling) handle.
    pub(super) fn add_handle(&self) -> Key {
        self.state.borrow_mut().handles.insert(Handle::default())
    }

    /// Whether a fling may start: the registered [`Env::fling`](crate::Env::fling) says
    /// [`FlingCurve::Host`] and the app is in the foreground, both read untracked. Reads
    /// signals: call it with no borrow held.
    fn host_may_start(&self) -> bool {
        let (config, foreground) = {
            let state = self.state.borrow();
            (state.config, state.foreground)
        };
        let host = config
            .and_then(|c| c.try_get_untracked())
            .is_some_and(|c| c.curve == FlingCurve::Host);
        host && foreground.and_then(|f| f.try_get_untracked()) == Some(true)
    }

    /// See [`HostFling::start`](super::HostFling::start); `now`: the dispatch time.
    pub(super) fn start(
        &self,
        key: Key,
        speed: f32,
        axis: FlingAxis,
        now: Option<i64>,
        out: &Outbox,
    ) -> bool {
        self.stop(key, out);
        let host = self.host_may_start();
        let mut state = self.state.borrow_mut();
        let s = &mut *state;
        let Some(handle) = s.handles.get_mut(key) else {
            return false;
        };
        if !host || !(speed.is_finite() && speed > 0.0) {
            return false;
        }
        let Some(index) = s.slots.iter().position(|slot| slot.owner.is_none()) else {
            return false;
        };
        // A free slot's count and flag are clear (see `free`).
        let slot = &mut s.slots[index];
        slot.owner = Some(key);
        let id = FlingId::of(index, slot.generation);
        *handle = Handle {
            running: Some(id),
            sample: None,
            start_speed: speed,
            start_ns: now,
        };
        out.push(PlatformRequest::FlingStart { id, speed, axis });
        true
    }

    /// See [`HostFling::sample`](super::HostFling::sample).
    pub(super) fn sample(&self, key: Key) -> Option<FlingSample> {
        self.state.borrow().handles.get(key).and_then(|h| h.sample)
    }

    /// See [`HostFling::is_running`](super::HostFling::is_running).
    pub(super) fn is_running(&self, key: Key) -> bool {
        let state = self.state.borrow();
        state.handles.get(key).is_some_and(|h| h.running.is_some())
    }

    /// See [`HostFling::start_time_ns`](super::HostFling::start_time_ns).
    pub(super) fn start_time_ns(&self, key: Key) -> Option<i64> {
        self.state
            .borrow()
            .handles
            .get(key)
            .and_then(|h| h.start_ns)
    }

    /// Sets slot `index`'s next generation, to test the wrap.
    #[cfg(test)]
    pub(super) fn set_generation(&self, index: usize, generation: u32) {
        self.state.borrow_mut().slots[index].generation = generation;
    }

    /// See [`HostFling::stop`](super::HostFling::stop).
    pub(super) fn stop(&self, key: Key, out: &Outbox) {
        let mut state = self.state.borrow_mut();
        let s = &mut *state;
        let Some(handle) = s.handles.get_mut(key) else {
            return;
        };
        let running = handle.running.take();
        *handle = Handle::default();
        if let Some(id) = running {
            free(&mut s.slots[id.slot()]);
            out.push(PlatformRequest::FlingStop { id });
        }
    }

    /// The handle's scope went: stops its fling and forgets it.
    pub(super) fn drop_handle(&self, key: Key, out: &Outbox) {
        self.stop(key, out);
        self.state.borrow_mut().handles.remove(key);
    }

    /// A report from the host (see [`App::report_fling`](crate::App::report_fling)). Touches no
    /// heap.
    pub(crate) fn report(
        &self,
        id: FlingId,
        travelled: f32,
        speed: f32,
        state: FlingState,
        time_ns: i64,
    ) {
        if !(travelled.is_finite() && speed.is_finite()) {
            return;
        }
        let mut guard = self.state.borrow_mut();
        let s = &mut *guard;
        let slot = &mut s.slots[id.slot()];
        let Some(owner) = slot.owner.filter(|_| slot.generation == id.generation()) else {
            return;
        };
        let Some(handle) = s.handles.get_mut(owner) else {
            return;
        };
        // Neither the distance nor the time goes back within one fling.
        let (travelled_before, time_before) = handle
            .sample
            .map_or((0.0, i64::MIN), |s| (s.travelled, s.time_ns));
        handle.sample = Some(FlingSample {
            travelled: travelled.max(travelled_before),
            speed: speed.max(0.0),
            time_ns: time_ns.max(time_before),
            state,
        });
        slot.reported = true;
        if state != FlingState::Moving {
            // Ended by the host, which sends no more and needs no stop. The handle keeps the
            // final sample; the slot is free at once, so a view that finished holds none.
            handle.running = None;
            free(slot);
        }
    }

    /// The watchdog, as a frame at `now` begins: a running fling with no report since the last
    /// frame misses one, and at [`MISSED_REPORTS`] in a row it is dropped and a stop queued.
    /// A fling started outside a frame or event counts from this frame. Touches no heap unless
    /// it queues a stop.
    pub(crate) fn begin_frame(&self, now: i64, out: &Outbox) {
        let mut guard = self.state.borrow_mut();
        let s = &mut *guard;
        for index in 0..MAX_HOST_FLINGS {
            let slot = &mut s.slots[index];
            let Some(owner) = slot.owner else {
                continue;
            };
            let Some(handle) = s.handles.get_mut(owner) else {
                continue;
            };
            handle.start_ns.get_or_insert(now);
            if std::mem::take(&mut slot.reported) {
                slot.missed = 0;
                continue;
            }
            slot.missed += 1;
            if slot.missed >= MISSED_REPORTS {
                drop_fling(slot, index, handle, now, out);
            }
        }
    }

    /// Drops every running fling at `now` (see [`App::drop_host_flings`](crate::App::drop_host_flings)).
    pub(crate) fn drop_all(&self, now: i64, out: &Outbox) {
        let mut guard = self.state.borrow_mut();
        let s = &mut *guard;
        for index in 0..MAX_HOST_FLINGS {
            let slot = &mut s.slots[index];
            let Some(owner) = slot.owner else {
                continue;
            };
            if let Some(handle) = s.handles.get_mut(owner) {
                drop_fling(slot, index, handle, now, out);
            }
        }
    }
}

/// Frees `slot`: its next fling gets the next generation (wrapping below [`GENERATIONS`],
/// skipping 0), so reports for the one that went are ignored.
fn free(slot: &mut Slot) {
    let next = slot.generation + 1;
    *slot = Slot {
        generation: if next < GENERATIONS { next } else { 1 },
        ..Slot::FREE
    };
}

/// Ends the fling in `slot` (number `index`) as [`FlingState::Dropped`] at `now`, where it last
/// was (or at its start), and asks the host to stop it.
fn drop_fling(slot: &mut Slot, index: usize, handle: &mut Handle, now: i64, out: &Outbox) {
    let id = FlingId::of(index, slot.generation);
    let (travelled, speed) = handle
        .sample
        .map_or((0.0, handle.start_speed), |s| (s.travelled, s.speed));
    handle.sample = Some(FlingSample::new(travelled, speed, now, FlingState::Dropped));
    handle.running = None;
    free(slot);
    out.push(PlatformRequest::FlingStop { id });
}
