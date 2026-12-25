//! The pacing of the shows and the ends: one show in flight and one waiting content per live
//! update, the newest content replacing the waiting one, and what each `PluginError` does.
//!
//! The platform half answers a show `MIN_UPDATE_INTERVAL_MS` after it posts, so the answer is the
//! interval: the next show goes out when it arrives. No Rust timer is involved, which matters
//! because a frame-driven timer does not run while the app has no surface.

use framebind_core::Signal;
use framebind_core::plugin::{Payload, PluginError, Writer};

use super::{End, OwedEnd, Plugin, Registry, Slot, Wake, registry};
use crate::limits::MAX_BUSY_RETRIES;
use crate::status::Refusal;
use crate::wire::{self, Outcome, ShowReply};
use crate::{CHANNEL, LiveState};

/// What to do after an answer changed a slot, once no borrow is held.
struct Step {
    /// A state to set on the live update's signal.
    state: Option<(Signal<LiveState>, LiveState)>,
    next: Next,
}

enum Next {
    Nothing,
    /// Send the waiting content.
    Pump,
    /// Ask the receiver to send the busy show again.
    Retry,
}

/// What `take_next_send` found.
enum Take {
    Nothing,
    /// The show to send. It is finished only as the argument of the call.
    Send(Plugin, Writer),
}

/// A call of the plugin's own, made inside its scope: the owner of the call is that scope, so
/// the end of a screen that triggered it cancels nothing.
pub(super) fn call_in_plugin_scope(
    plugin: &Plugin,
    method: u32,
    payload: Vec<u8>,
    on_reply: impl FnOnce(Result<Payload, PluginError>) + 'static,
) {
    plugin.scope.run(|| {
        // The plugin never cancels a call of its own, so the handle is not kept.
        CHANNEL.call(method, payload, on_reply);
    });
}

/// Sends an end. `sent_again` counts the sends made again at once so far: a busy answer sends it
/// again up to `MAX_BUSY_RETRIES` times, and then the end is owed (`Registry::end_refused`).
pub(super) fn send_end(plugin: &Plugin, end: End, sent_again: u32) {
    let (method, payload) = match &end {
        End::One(id) => (wire::END, wire::end(*id)),
        End::All(_) => (wire::END_ALL, Vec::new()),
    };
    call_in_plugin_scope(plugin, method, payload, move |reply| {
        if matches!(reply, Err(PluginError::Busy)) {
            registry().end_refused(end, sent_again);
        } else {
            registry().end_taken(&end);
        }
    });
}

/// What a `PluginError` means for a show. A busy queue is handled before this.
fn refusal_for(error: &PluginError) -> Refusal {
    match error {
        PluginError::Missing | PluginError::HostGone | PluginError::UnknownMethod => {
            Refusal::Unavailable
        }
        // A broken message, a message over the limit, a throw in the Kotlin half, a timeout or
        // a cancel (a blocking call's, never a UI call's), and any error added later.
        _ => Refusal::Failed,
    }
}

impl Slot {
    /// The slot is finished with `state`: nothing more is sent, and what waits is wiped.
    fn close(&mut self, state: LiveState) -> Step {
        // A refusal before anything was shown posted nothing, so its end has nothing to cancel.
        let posted_nothing = matches!(
            state,
            LiveState::Refused(
                Refusal::NotificationsOff | Refusal::ChannelOff | Refusal::Unavailable
            )
        );
        if posted_nothing && !self.shown_once {
            self.posted = false;
        }
        self.closed = true;
        self.waiting = None;
        self.in_flight = None;
        Step {
            state: Some((self.state, state)),
            next: Next::Nothing,
        }
    }

    /// A show was answered.
    fn accept(&mut self, reply: ShowReply) -> Step {
        self.busy_in_a_row = 0;
        self.in_flight = None;
        match reply.outcome {
            Outcome::Shown => {
                self.shown_once = true;
                let next = if self.waiting.is_some() {
                    Next::Pump
                } else {
                    Next::Nothing
                };
                Step {
                    state: Some((
                        self.state,
                        LiveState::Shown {
                            promotion: reply.promotion,
                        },
                    )),
                    next,
                }
            }
            Outcome::NotificationsOff => self.close(LiveState::Refused(Refusal::NotificationsOff)),
            Outcome::ChannelOff => self.close(LiveState::Refused(Refusal::ChannelOff)),
            Outcome::Removed => {
                self.posted = false;
                self.close(LiveState::Removed)
            }
        }
    }

    /// A show was answered busy: it is sent again unless it was already sent
    /// `MAX_BUSY_RETRIES` more times in a row. The newest content goes out: the waiting one,
    /// else the show that was refused.
    fn answered_busy(&mut self) -> Step {
        self.busy_in_a_row += 1;
        if self.busy_in_a_row > MAX_BUSY_RETRIES {
            return self.close(LiveState::Refused(Refusal::Failed));
        }
        let refused = self.in_flight.take();
        if self.waiting.is_none() {
            self.waiting = refused;
        }
        Step {
            state: None,
            next: Next::Retry,
        }
    }

    /// What an answer, or a failed call, did to the slot.
    fn answered(&mut self, result: Result<Payload, PluginError>) -> Step {
        self.sending = false;
        match result {
            Ok(payload) => match wire::show_reply(&payload) {
                Ok(reply) => self.accept(reply),
                Err(error) => self.close(LiveState::Refused(refusal_for(&error))),
            },
            Err(PluginError::Busy) => self.answered_busy(),
            Err(error) => self.close(LiveState::Refused(refusal_for(&error))),
        }
    }
}

/// The ends: each is sent until the platform half takes it, for as long as the app runs.
impl Registry {
    /// The retry of a busy end. An end-all becomes one end for each live update it closed, so the
    /// retry never reaches a live update that was started after it; one that closed none goes out
    /// again only while none is shown, since the next show has the platform half clear the screen
    /// first.
    pub(super) fn send_end_again(&self, end: End, sent_again: u32) {
        let plugin = self.plugin();
        match end {
            End::All(ids) if ids.is_empty() => {
                if !self.inner.borrow().slots.iter().any(|slot| slot.posted) {
                    send_end(&plugin, End::All(ids), sent_again);
                }
            }
            End::All(ids) => {
                for id in ids {
                    send_end(&plugin, End::One(id), sent_again);
                }
            }
            End::One(_) => send_end(&plugin, end, sent_again),
        }
    }

    /// A full queue refused an end. It is sent again at the next delivery, `MAX_BUSY_RETRIES` times,
    /// and is owed after that, or when the app's own queue is full too.
    fn end_refused(&self, end: End, sent_again: u32) {
        let plugin = self.plugin();
        let again = Wake::EndAgain(end.clone(), sent_again + 1);
        if sent_again < MAX_BUSY_RETRIES && plugin.wake.send(again).is_ok() {
            return;
        }
        match end {
            End::All(ids) if !ids.is_empty() => {
                for id in ids {
                    self.owe(End::One(id));
                }
            }
            End::One(_) | End::All(_) => self.owe(end),
        }
        plugin.timer.start(&plugin.wake);
    }

    fn owe(&self, end: End) {
        let owed = &mut self.inner.borrow_mut().owed;
        match owed.iter_mut().find(|owed| owed.end == end) {
            Some(known) => known.is_sent = false,
            None => owed.push(OwedEnd {
                end,
                is_sent: false,
            }),
        }
    }

    /// The platform half answered an end: nothing is owed for it. An answer that is an error is no
    /// refusal: the half got the end, and makes a removal that failed again by itself.
    fn end_taken(&self, end: &End) {
        let mut inner = self.inner.borrow_mut();
        inner.owed.retain(|owed| owed.end != *end);
        if inner.owed.is_empty()
            && let Some(plugin) = &inner.plugin
        {
            plugin.timer.reset();
        }
    }

    /// Sends each owed end that is not on its way. A refusal starts the timer again.
    pub(super) fn send_owed_ends(&self) {
        let mut inner = self.inner.borrow_mut();
        let is_shown = inner.slots.iter().any(|slot| slot.posted);
        // The next show had the platform half clear the screen, so an end-all is owed no more.
        inner
            .owed
            .retain(|owed| owed.is_sent || !is_shown || matches!(owed.end, End::One(_)));
        let waiting = inner.owed.iter_mut().filter(|owed| !owed.is_sent);
        let ends: Vec<End> = waiting
            .map(|owed| {
                owed.is_sent = true;
                owed.end.clone()
            })
            .collect();
        drop(inner);
        for end in ends {
            send_end(&self.plugin(), end, MAX_BUSY_RETRIES);
        }
    }

    /// The ids of the owed ends that are not on their way, for an end-all that takes them over.
    pub(super) fn take_owed_ends(&self) -> Vec<u32> {
        let mut inner = self.inner.borrow_mut();
        let (sent, waiting) = std::mem::take(&mut inner.owed)
            .into_iter()
            .partition(|owed| owed.is_sent);
        inner.owed = sent;
        let id = |owed: OwedEnd| match owed.end {
            End::One(id) => Some(id),
            End::All(_) => None,
        };
        Vec::into_iter(waiting).filter_map(id).collect()
    }
}

impl Registry {
    /// Sends the waiting content of live update `id` when no show of it is in flight.
    pub(super) fn pump(&self, id: u32) {
        match self.take_next_send(id) {
            Take::Nothing => {}
            Take::Send(plugin, show) => {
                call_in_plugin_scope(&plugin, wire::SHOW, show.finish(), move |result| {
                    registry().show_answered(id, result);
                });
            }
        }
    }

    fn take_next_send(&self, id: u32) -> Take {
        let mut inner = self.inner.borrow_mut();
        let Some(plugin) = inner.plugin.clone() else {
            return Take::Nothing;
        };
        let Some(slot) = inner.slots.iter_mut().find(|slot| slot.id == id) else {
            return Take::Nothing;
        };
        if slot.sending {
            return Take::Nothing;
        }
        let Some(content) = slot.waiting.take() else {
            return Take::Nothing;
        };
        let show = wire::show(id, &content);
        slot.sending = true;
        slot.posted = true;
        slot.in_flight = Some(content);
        Take::Send(plugin, show)
    }

    /// A show's reply, or the failure of its call, arrived.
    fn show_answered(&self, id: u32, result: Result<Payload, PluginError>) {
        // A live update whose handle is gone, though its end was refused, is ended here and not
        // answered.
        self.catch_up();
        let step = {
            let mut inner = self.inner.borrow_mut();
            let Some(slot) = inner.slots.iter_mut().find(|slot| slot.id == id) else {
                // Its handle went: the answer changes nothing.
                return;
            };
            if slot.closed {
                return;
            }
            slot.answered(result)
        };
        self.finish(id, step);
    }

    /// Carries out a step: sets the state, then sends or queues what it asks for.
    fn finish(&self, id: u32, step: Step) {
        if let Some((state, value)) = step.state {
            state.set(value);
        }
        match step.next {
            Next::Nothing => {}
            Next::Pump => self.pump(id),
            Next::Retry => {
                if self.plugin().wake.send(Wake::ShowAgain(id)).is_err() {
                    self.refuse(id, Refusal::Failed);
                }
            }
        }
    }

    /// Closes live update `id` as refused.
    fn refuse(&self, id: u32, refusal: Refusal) {
        let step = {
            let mut inner = self.inner.borrow_mut();
            let Some(slot) = inner.slots.iter_mut().find(|slot| slot.id == id) else {
                return;
            };
            slot.close(LiveState::Refused(refusal))
        };
        self.finish(id, step);
    }
}
