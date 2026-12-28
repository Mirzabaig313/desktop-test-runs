//! The host flings of one runtime: the handles, the slots of the running flings, and the watchdog.

use std::cell::RefCell;
use std::rc::Rc;

use super::host::{GENERATIONS, MAX_HOST_FLINGS};
use super::{FlingAxis, FlingConfig, FlingCurve, FlingId, FlingSample, FlingState};
use crate::animation::{Key, Slots};
use crate::reactive::{Signal, current_runtime_id, extension};
use crate::text_input::{Outbox, PlatformRequest};

/// A fling with no report for this many frames in a row is dropped. Frames are counted and not
/// time, so one late frame does not trip it.
const MISSED_REPORTS: u32 = 3;

pub(crate) fn host_flings() -> Rc<HostFlings> {
    extension::<HostFlings>()
}

/// The host flings of one runtime. No user code runs and no signal is written while it is borrowed.
pub(crate) struct HostFlings {
    state: RefCell<State>,
}

struct State {
    /// [`Env::fling`](crate::Env::fling), or `None` in a runtime with no app, where no fling
    /// starts.
    config: Option<Signal<FlingConfig>>,
    /// [`Env::foreground`](crate::Env::foreground).
    foreground: Option<Signal<bool>>,
    handles: Slots<Handle>,
    slots: [Slot; MAX_HOST_FLINGS],
}

/// One fling the host may run.
#[derive(Clone, Copy)]
struct Slot {
    /// The generation of the current or next fling's id.
    generation: u32,
    /// The handle whose fling runs here, or `None` when free.
    owner: Option<Key>,
    /// Whether a report came since the last frame began.
    reported: bool,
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

/// The state of a [`HostFling`](super::HostFling).
#[derive(Default)]
struct Handle {
    running: Option<FlingId>,
    /// The latest report, or the final sample of the fling that ended.
    sample: Option<FlingSample>,
    start_speed: f32,
    start_ns: Option<i64>,
}

impl Default for HostFlings {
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
    pub(crate) fn set_env(&self, config: Signal<FlingConfig>, foreground: Signal<bool>) {
        let mut state = self.state.borrow_mut();
        state.config = Some(config);
        state.foreground = Some(foreground);
    }

    pub(super) fn add_handle(&self) -> Key {
        self.state.borrow_mut().handles.insert(Handle::default())
    }

    /// Whether a fling may start. Reads signals, so call it with no borrow held.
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
        // `free` has reset the slot's count and flag.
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

    pub(super) fn sample(&self, key: Key) -> Option<FlingSample> {
        self.state.borrow().handles.get(key).and_then(|h| h.sample)
    }

    pub(super) fn is_running(&self, key: Key) -> bool {
        let state = self.state.borrow();
        state.handles.get(key).is_some_and(|h| h.running.is_some())
    }

    pub(super) fn start_time_ns(&self, key: Key) -> Option<i64> {
        self.state
            .borrow()
            .handles
            .get(key)
            .and_then(|h| h.start_ns)
    }

    #[cfg(test)]
    pub(super) fn set_generation(&self, index: usize, generation: u32) {
        self.state.borrow_mut().slots[index].generation = generation;
    }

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

    /// Stops the handle's fling and forgets the handle, when its scope goes.
    pub(super) fn drop_handle(&self, key: Key, out: &Outbox) {
        self.stop(key, out);
        self.state.borrow_mut().handles.remove(key);
    }

    /// A report from the host (see [`App::report_fling`](crate::App::report_fling)).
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
            // The host sends no more and needs no stop. The handle keeps the final sample.
            handle.running = None;
            free(slot);
        }
    }

    /// The watchdog, as a frame at `now` begins: drops a fling after [`MISSED_REPORTS`] frames
    /// without a report. A fling started outside a frame or an event counts from this frame.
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

    /// Drops every running fling at `now`.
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

/// Frees `slot` and moves on its generation, skipping 0, so late reports are ignored.
fn free(slot: &mut Slot) {
    let next = slot.generation + 1;
    *slot = Slot {
        generation: if next < GENERATIONS { next } else { 1 },
        ..Slot::FREE
    };
}

/// Ends the fling in slot number `index` as [`FlingState::Dropped`] where it last was, and asks the
/// host to stop it.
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
