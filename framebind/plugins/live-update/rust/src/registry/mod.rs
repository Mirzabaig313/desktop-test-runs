//! The live updates of one app: the slots, the plugin's scope and the receiver that its handles
//! and its retries send to.
//!
//! The registry lives in `app_local` under its own private type and is reached only from code
//! that runs inside the runtime: `start`, `end_all`, a handle's methods and the plugin's own
//! callbacks. A handle's `Drop` never reaches it: it sends its id through a [`UiSender`], and
//! the receiver releases the slot at the next delivery.
//!
//! No `RefCell` borrow is held while a signal is set or a call is made. Every call of the plugin
//! runs inside the plugin's own scope, so a screen's scope ending never cancels one.

pub(crate) mod end_timer;
mod pacing;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use framebind_core::{
    Scope, Signal, UiSender, app_local, create_root_scope, create_scope, signal, ui_channel,
};

use self::end_timer::EndTimer;
use crate::handle::LiveUpdate;
use crate::limits::MAX_LIVE_UPDATES;
use crate::wipe::Wiped;
use crate::{LiveContent, LiveState, LiveUpdateError};

/// What the plugin's receiver is sent. Plain data, so a handle may send it from anywhere.
#[derive(Debug, Clone)]
pub(crate) enum Wake {
    /// A handle was dropped: end its live update and free its slot.
    Release(u32),
    /// A show that was answered busy is sent again.
    ShowAgain(u32),
    /// An end that was answered busy is sent again; the count is the sends made again so far.
    EndAgain(End, u32),
    /// The ends that are owed are sent again.
    SendOwed,
}

/// What an end addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum End {
    One(u32),
    /// An end-all, with the ids of the live updates it closed. A busy end-all is sent again as
    /// one end for each of them, so the retry cannot cancel a live update started after it. With
    /// no id it is for what an earlier run of the app left, and is sent again as it is while no
    /// live update is shown.
    All(Vec<u32>),
}

/// An end that a full queue refused more than `MAX_BUSY_RETRIES` times in a row: what it is for may
/// still be on screen, so it is kept until the platform half takes it.
struct OwedEnd {
    /// One live update, or an end-all with no id.
    end: End,
    /// It was sent again and is not answered.
    is_sent: bool,
}

/// The plugin's scope, which nothing owns, and the sender of its receiver.
#[derive(Clone)]
struct Plugin {
    scope: Scope,
    wake: UiSender<Wake>,
    timer: Arc<EndTimer>,
}

/// One live update.
struct Slot {
    id: u32,
    /// Owns `state`; a child of the plugin's scope, disposed with the slot.
    scope: Scope,
    state: Signal<LiveState>,
    /// Set by the handle's `Drop` when its send was refused: the plugin releases the slot when it
    /// next runs.
    lost: Rc<Cell<bool>>,
    /// The newest content, waiting to be sent. A newer one replaces it. The slot holds the
    /// content's texts, which is why they are wiped when they drop or are replaced; each send
    /// encodes them again into a `Writer` that is finished only as the argument of the call.
    waiting: Option<Wiped<LiveContent>>,
    /// The content of the show in flight, kept for a busy answer.
    in_flight: Option<Wiped<LiveContent>>,
    /// A show of this live update was sent and not answered.
    sending: bool,
    busy_in_a_row: u32,
    /// No more shows: refused, removed or ended.
    closed: bool,
    /// Android may hold a notification of this live update, so its handle's end sends an end:
    /// set when a show is sent, and cleared by a removal and by a refusal before any show was
    /// shown.
    posted: bool,
    /// A show of this live update was answered as shown.
    shown_once: bool,
}

#[derive(Default)]
struct Inner {
    plugin: Option<Plugin>,
    slots: Vec<Slot>,
    /// The ends that are kept. Each id counts as one of the `MAX_LIVE_UPDATES`, and an end-all
    /// with no id is here at most once.
    owed: Vec<OwedEnd>,
    next_id: u32,
}

impl Inner {
    /// The live updates that hold a slot, and the ended ones whose end is owed.
    fn live_count(&self) -> usize {
        let is_apart = |owed: &&OwedEnd| match owed.end {
            End::One(id) => !self.slots.iter().any(|slot| slot.id == id),
            End::All(_) => false,
        };
        self.slots.len() + self.owed.iter().filter(is_apart).count()
    }

    fn holds_id(&self, id: u32) -> bool {
        self.slots.iter().any(|slot| slot.id == id)
            || self.owed.iter().any(|owed| owed.end == End::One(id))
    }
}

/// The state of every live update of the app. The private key of its `app_local` value.
#[derive(Default)]
pub(crate) struct Registry {
    inner: RefCell<Inner>,
}

pub(crate) fn registry() -> Rc<Registry> {
    app_local::<Registry>()
}

impl Registry {
    /// Made on first use: the scope and the receiver outlive the screen that started the first
    /// live update, because the scope is a root scope.
    fn plugin(&self) -> Plugin {
        let existing = self.inner.borrow().plugin.clone();
        if let Some(plugin) = existing {
            return plugin;
        }
        let scope = create_root_scope();
        let wake = scope.run(|| ui_channel(|wake: Wake| registry().wake(wake)));
        let timer = EndTimer::new();
        let plugin = Plugin { scope, wake, timer };
        self.inner.borrow_mut().plugin = Some(plugin.clone());
        plugin
    }

    /// Starts a live update: checks the content, takes a slot and sends the first show.
    pub(crate) fn start(&self, content: LiveContent) -> Result<LiveUpdate, LiveUpdateError> {
        // From here every path drops the content wiped, a refused one included.
        let content = Wiped::new(content);
        content.validate()?;
        self.catch_up();
        let live = self.add_slot(content)?;
        self.pump(live.id());
        Ok(live)
    }

    fn add_slot(&self, content: Wiped<LiveContent>) -> Result<LiveUpdate, LiveUpdateError> {
        let plugin = self.plugin();
        if self.inner.borrow().live_count() >= MAX_LIVE_UPDATES {
            return Err(LiveUpdateError::TooManyLiveUpdates);
        }
        let id = self.next_free_id();
        let scope = create_scope(Some(plugin.scope));
        let state = scope.run(|| signal(LiveState::Starting));
        let lost = Rc::new(Cell::new(false));
        self.inner.borrow_mut().slots.push(Slot {
            id,
            scope,
            state,
            lost: Rc::clone(&lost),
            waiting: Some(content),
            in_flight: None,
            sending: false,
            busy_in_a_row: 0,
            closed: false,
            posted: false,
            shown_once: false,
        });
        Ok(LiveUpdate::new(id, state, plugin.wake, plugin.timer, lost))
    }

    /// The next id no live update holds. Ids count up and wrap.
    fn next_free_id(&self) -> u32 {
        let mut inner = self.inner.borrow_mut();
        loop {
            inner.next_id = inner.next_id.wrapping_add(1);
            let id = inner.next_id;
            if !inner.holds_id(id) {
                return id;
            }
        }
    }

    /// Replaces the waiting content of live update `id`, and sends it when no show is in
    /// flight. A live update that ended, was removed or was refused takes none.
    pub(crate) fn update(&self, id: u32, content: LiveContent) -> Result<(), LiveUpdateError> {
        let content = Wiped::new(content);
        if !self.is_open(id) {
            return Err(LiveUpdateError::Ended);
        }
        content.validate()?;
        {
            let mut inner = self.inner.borrow_mut();
            let Some(slot) = inner.slots.iter_mut().find(|slot| slot.id == id) else {
                return Err(LiveUpdateError::Ended);
            };
            // The old waiting content drops here and wipes itself.
            slot.waiting = Some(content);
        }
        self.pump(id);
        Ok(())
    }

    fn is_open(&self, id: u32) -> bool {
        self.inner
            .borrow()
            .slots
            .iter()
            .any(|slot| slot.id == id && !slot.closed)
    }

    /// Ends and frees the slot of a handle that was dropped.
    fn release(&self, id: u32) {
        let slot = {
            let mut inner = self.inner.borrow_mut();
            let at = inner.slots.iter().position(|slot| slot.id == id);
            at.map(|at| inner.slots.remove(at))
        };
        let Some(slot) = slot else { return };
        if slot.posted {
            pacing::send_end(&self.plugin(), End::One(id), 0);
        }
        // The slot's signal goes with its scope, and the slot's copies wipe themselves.
        slot.scope.dispose();
    }

    /// Does what is left over, wherever the plugin runs: releases the lost slots and sends the owed
    /// ends again.
    fn catch_up(&self) {
        self.release_lost();
        self.send_owed_ends();
    }

    /// Releases every slot whose handle was dropped without its end reaching the receiver.
    fn release_lost(&self) {
        let lost: Vec<u32> = self
            .inner
            .borrow()
            .slots
            .iter()
            .filter(|slot| slot.lost.get())
            .map(|slot| slot.id)
            .collect();
        for id in lost {
            self.release(id);
        }
    }

    /// Ends every live update: drops what waits, sets the open ones to `Ended` and sends one
    /// end-all. The slots stay until their handles go.
    pub(crate) fn end_all(&self) {
        self.release_lost();
        let plugin = self.plugin();
        let mut ids = self.take_owed_ends();
        let mut ended: Vec<Signal<LiveState>> = Vec::new();
        {
            let mut inner = self.inner.borrow_mut();
            for slot in &mut inner.slots {
                if slot.posted {
                    ids.push(slot.id);
                }
                if !slot.closed {
                    ended.push(slot.state);
                }
                slot.closed = true;
                slot.posted = false;
                slot.waiting = None;
                slot.in_flight = None;
            }
        }
        for state in ended {
            state.set(LiveState::Ended);
        }
        pacing::send_end(&plugin, End::All(ids), 0);
    }

    #[cfg(test)]
    pub(crate) fn timer(&self) -> Arc<EndTimer> {
        self.plugin().timer
    }

    /// The receiver of the plugin's scope.
    fn wake(&self, wake: Wake) {
        self.catch_up();
        match wake {
            Wake::Release(id) => self.release(id),
            Wake::ShowAgain(id) => self.pump(id),
            // Sent above.
            Wake::SendOwed => {}
            Wake::EndAgain(end, sent_again) => self.send_end_again(end, sent_again),
        }
    }

    /// Sends the name of the notification channel, in the plugin's scope so the call outlives
    /// the screen that made it. The reply is not read: a name that does not arrive leaves the
    /// channel with the app's label.
    pub(crate) fn send_channel_name(&self, payload: Vec<u8>) {
        pacing::call_in_plugin_scope(&self.plugin(), crate::wire::SET_CHANNEL_NAME, payload, drop);
    }
}

/// The app is gone, and the end timer's thread with it.
impl Drop for Registry {
    fn drop(&mut self) {
        if let Some(plugin) = &self.inner.get_mut().plugin {
            plugin.timer.stop();
        }
    }
}
