//! Which posts of notifications are over, and which may still arrive.

use std::sync::{Mutex, MutexGuard, PoisonError};

use framebind_plugin_live_update::MAX_LIVE_UPDATES;
use framebind_plugin_live_update::platform::Removal;

use super::NoticeId;

/// The posts of one process: every half of it posts under the same names. It holds numbers only.
pub(crate) struct Posts {
    /// The run of the app, not 0.
    run: u64,
    state: Mutex<State>,
}

struct State {
    /// The number of the newest post; the first is 1.
    last: u64,
    slots: [Slot; MAX_LIVE_UPDATES],
}

#[derive(Clone, Copy)]
struct Slot {
    /// The newest post in the slot; 0 for none.
    newest: u64,
    /// The posts up to this number are over.
    ended: u64,
    /// How often the slot was ended.
    ends: u64,
    arrival: Arrival,
}

/// Whether the system may still deliver the slot's newest post.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrival {
    /// None is on its way.
    Settled,
    Expected,
    /// An end found none, and asked the engine for a second one.
    AskedOnce,
}

impl Posts {
    pub(crate) fn new(run: u64) -> Posts {
        let slot = Slot {
            newest: 0,
            ended: 0,
            ends: 0,
            arrival: Arrival::Settled,
        };
        Posts {
            run,
            state: Mutex::new(State {
                last: 0,
                slots: [slot; MAX_LIVE_UPDATES],
            }),
        }
    }

    #[cfg(all(test, target_vendor = "apple"))]
    pub(crate) fn run(&self) -> u64 {
        self.run
    }

    /// No code of anyone else's runs under the lock, so a poisoned one is whole.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How often `slot` was ended.
    pub(super) fn ends(&self, slot: usize) -> u64 {
        self.lock().slots[slot].ends
    }

    /// A post that is made now in `slot`; `None` when the slot was ended since it had `ends` ends.
    pub(super) fn begin(&self, slot: usize, ends: u64) -> Option<NoticeId> {
        let mut state = self.lock();
        if state.slots[slot].ends != ends {
            return None;
        }
        state.last += 1;
        let number = state.last;
        state.slots[slot].newest = number;
        state.slots[slot].arrival = Arrival::Expected;
        Some(NoticeId {
            slot,
            run: self.run,
            number,
        })
    }

    /// The system took a post in `slot`, maybe after an end looked for it.
    pub(super) fn landed(&self, slot: usize) {
        self.lock().slots[slot].arrival = Arrival::Expected;
    }

    /// The posts made so far in `slots` are over.
    pub(super) fn end(&self, slots: &[usize]) {
        let mut state = self.lock();
        let last = state.last;
        for slot in slots {
            state.slots[*slot].ended = last;
            state.slots[*slot].ends += 1;
        }
    }

    /// Whether the live update of post `id` ended. One of another run of the app is over, and so is
    /// one with a number no post has, 0.
    pub(super) fn is_over(&self, id: NoticeId) -> bool {
        let state = self.lock();
        let slot = state.slots.get(id.slot);
        id.run != self.run || slot.is_none_or(|slot| id.number <= slot.ended)
    }

    /// What an end of `slots` did, once the system lists none of them; `seen` is what it listed
    /// before that.
    pub(super) fn settle(&self, slots: &[usize], seen: &[NoticeId]) -> Removal {
        let mut state = self.lock();
        let mut removal = Removal::Done;
        for at in slots {
            let slot = &mut state.slots[*at];
            let has_arrived = seen
                .iter()
                .any(|id| id.slot == *at && id.run == self.run && id.number >= slot.newest);
            slot.arrival = match slot.arrival {
                Arrival::Expected if !has_arrived => {
                    removal = Removal::Asked;
                    Arrival::AskedOnce
                }
                _ => Arrival::Settled,
            };
        }
        removal
    }
}
