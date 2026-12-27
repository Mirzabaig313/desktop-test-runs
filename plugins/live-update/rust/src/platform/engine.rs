//! The decisions of a Live Updates half, over the platform's live statuses as a [`LiveSurface`]:
//! what each call does, and when it is answered.

use std::fmt;
use std::sync::Arc;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf, PluginError};

use super::decode::{read_channel_name, read_empty, read_end, read_show};
use super::reply::{access_reply, empty_reply, opened_reply};
use super::shared::Shared;
use super::{
    ACCESS, END, END_ALL, LiveSurface, OPEN_PROMOTION_SETTINGS, REQUEST_NOTIFICATIONS,
    SET_CHANNEL_NAME, SHOW,
};
use crate::CHANNEL;

/// A Live Updates half over a [`LiveSurface`]: a [`PlatformHalf`] on the plugin's channel that a
/// platform's half hands its calls and hooks to. Kotlin twin `LiveUpdatePlugin`.
///
/// - A request that does not decode, or whose content breaks a rule of
///   [`LiveContent`](crate::LiveContent), is `PluginError::BadMessage` and reaches no surface.
/// - The first call has the surface remove what an earlier run of the app left.
/// - A [`SHOW`] posts at once and is answered `MIN_UPDATE_INTERVAL_MS` after its post, from the
///   thread `framebind-live-pace`, so no `framebind-plugin` thread waits for the interval. A show
///   the surface fails is answered at once.
/// - A live update takes one of `MAX_LIVE_UPDATES` slots at its first show, and gives it back when
///   it ends, when the user or the system removed it, and when its first show posted nothing. A show
///   of one more is a bad message, as in the Kotlin half.
/// - An [`END`] or an [`END_ALL`] removes what it ended before it is answered, and answers the
///   shows of it that still wait for their interval. A removal that fails is the call's error, and
///   is made again by the engine, with no other call needed.
/// - A live update with no show for its `stale_after_ms` is removed, where the system does not do
///   so ([`LiveSurface::removes_stale_posts`]), and its next show is answered as removed, as the
///   Kotlin half answers one whose notification timed out.
/// - [`SET_CHANNEL_NAME`] is checked and does nothing: only Android has a channel to name.
///
/// `cancel` does nothing: a show that was posted stays until its end, and one cancelled before its
/// post posts nothing. `close` drops the held answers, has `framebind-live-pace` remove what is on
/// screen, and waits for that at most [`MAX_CLOSE_REMOVAL_MS`](super::MAX_CLOSE_REMOVAL_MS). That
/// removal is the last try: what fails then is left to the first call of the next run. An
/// engine dropped without a close starts the same removal and waits for nothing.
///
/// `Debug` shows counts only.
pub struct LiveUpdateEngine<S: LiveSurface> {
    pub(super) shared: Arc<Shared<S>>,
}

impl<S: LiveSurface> LiveUpdateEngine<S> {
    /// An engine over `surface`, which runs nothing and starts no thread until the first call.
    pub fn new(surface: S) -> LiveUpdateEngine<S> {
        LiveUpdateEngine {
            shared: Arc::new(Shared::new(surface)),
        }
    }

    fn access(&self, payload: &[u8]) -> Result<Vec<u8>, PluginError> {
        read_empty(payload)?;
        self.shared.settle_before_call()?;
        self.shared.surface.access().map(access_reply)
    }

    fn open_promotion_settings(&self, payload: &[u8]) -> Result<Vec<u8>, PluginError> {
        read_empty(payload)?;
        self.shared.settle_before_call()?;
        let opened = self.shared.surface.open_promotion_settings()?;
        Ok(opened_reply(opened))
    }

    fn set_channel_name(&self, payload: &[u8]) -> Result<Vec<u8>, PluginError> {
        read_channel_name(payload)?;
        self.shared.settle_before_call()?;
        Ok(empty_reply())
    }

    /// Keeps the reply for the surface's answer.
    fn request_notifications(&self, call: HalfCall) {
        let is_ready = read_empty(call.payload()).and_then(|()| self.shared.settle_before_call());
        if let Err(error) = is_ready {
            return call.reply(Err(error));
        }
        let reply = call.into_reply();
        self.shared
            .surface
            .request_notifications(Box::new(move |access| {
                reply.send(access.map(access_reply));
            }));
    }

    /// The texts stay in the call's payload until the surface has returned; `into_reply` and
    /// `reply` wipe it.
    fn show(&self, call: HalfCall) {
        #[cfg(test)]
        self.shared.pass_show_gate();
        let posted = read_show(call.payload())
            .and_then(|(id, content)| self.shared.post(id, content, &call));
        match posted {
            Ok(posted) => self.shared.answer_after_interval(posted, call.into_reply()),
            Err(error) => call.reply(Err(error)),
        }
    }
}

impl<S: LiveSurface> PlatformHalf for LiveUpdateEngine<S> {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    /// 1, which has the calls run in arrival order: an end sent after a show never runs before it.
    fn concurrency(&self) -> usize {
        1
    }

    fn call(&self, call: HalfCall) {
        let answer = match call.method() {
            SHOW => return self.show(call),
            REQUEST_NOTIFICATIONS => return self.request_notifications(call),
            ACCESS => self.access(call.payload()),
            OPEN_PROMOTION_SETTINGS => self.open_promotion_settings(call.payload()),
            SET_CHANNEL_NAME => self.set_channel_name(call.payload()),
            END => read_end(call.payload())
                .and_then(|id| self.shared.end(id))
                .map(|()| empty_reply()),
            END_ALL => read_empty(call.payload())
                .and_then(|()| self.shared.end_all())
                .map(|()| empty_reply()),
            _ => Err(PluginError::UnknownMethod),
        };
        call.reply(answer);
    }

    /// An end that waited in the host's queue is made by the close. Anything else is dropped.
    fn unrun(&self, call: HalfCall) {
        let is_end = match call.method() {
            END => read_end(call.payload()).is_ok(),
            END_ALL => read_empty(call.payload()).is_ok(),
            _ => false,
        };
        if is_end {
            self.shared.note_unrun_end();
        }
    }

    fn close(&self) {
        self.shared.begin_close();
        self.shared.wait_for_removal();
    }
}

impl<S: LiveSurface> Drop for LiveUpdateEngine<S> {
    fn drop(&mut self) {
        self.shared.begin_close();
    }
}

impl<S: LiveSurface> fmt::Debug for LiveUpdateEngine<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (live, held) = self.shared.counts();
        f.debug_struct("LiveUpdateEngine")
            .field("live", &live)
            .field("held_answers", &held)
            .finish_non_exhaustive()
    }
}
