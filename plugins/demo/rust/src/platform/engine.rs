//! What each call of the demo half is answered, over the platform's values as a [`DemoSource`].

use std::fmt;
use std::sync::Arc;

use framebind_core::plugin::{
    Channel, HalfCall, HalfEvents, PermissionState, PlatformHalf, PluginError,
};

use super::shared::Shared;
use super::{
    DEVICE_INFO, FAIL, NOTIFICATIONS_ACCESS, SLOW, read_access_request, read_slow_request,
    write_access, write_device_info,
};
use crate::{CHANNEL, DeviceInfo};

/// The calls the half runs at once. A [`SLOW`] and an access request whose dialog is up each hold
/// a thread, so at 1 one of them would hold back every other call; a call past the fourth waits.
const CONCURRENCY: usize = 4;

/// The code and the message of every [`FAIL`] answer.
const FAILURE_CODE: i32 = 7;
const FAILURE: &str = "demo failure";

/// The platform's values the demo half answers with.
///
/// The engine calls both methods with no lock held, on the `framebind-plugin` thread of the call,
/// which may be another one each time; two may run at once. An idle thread ends, so a source keeps
/// nothing it set up on the thread (a COM apartment on Windows) from one call to the next. No hook
/// of the half's calls a source: a cancelled call's method runs to its end and its answer is
/// dropped.
///
/// An error is the call's answer: [`PluginError::Missing`] where the platform has none.
pub trait DemoSource: Send + Sync + 'static {
    /// The device's model, the OS version and the app's version, each empty when the platform
    /// does not give it. The reply cuts a longer string to 256 bytes.
    fn device_info(&self) -> Result<DeviceInfo, PluginError>;

    /// The state of the permission to post notifications: as it is when `ask` is false, else
    /// after the system's dialog, if one is needed. It may wait on this thread for the user's
    /// answer.
    fn notifications_access(&self, ask: bool) -> Result<PermissionState, PluginError>;
}

/// A demo half over a [`DemoSource`]: a [`PlatformHalf`] on the plugin's channel that a platform's
/// half hands its calls and hooks to. Kotlin twin `DemoPlugin`.
///
/// - [`DEVICE_INFO`] and [`NOTIFICATIONS_ACCESS`] answer what the source gives.
/// - [`FAIL`] and [`SLOW`] are the engine's own. A slow call waits on its thread; a cancel or the
///   close ends the wait at once.
/// - While the app listens, a [`TICK`](super::TICK) goes out each
///   [`TICK_INTERVAL_MS`](super::TICK_INTERVAL_MS) from the thread `framebind-demo-tick`, counted
///   from 1. The first `listen` starts the thread and `unlisten` or `close` ends it; a listen that
///   finds it still there keeps it, so there is one at most.
///
/// `listen`, `unlisten` and `close` wait only for a tick being sent, so none of an earlier listen
/// goes out after them.
/// `Debug` shows whether it ticks and how many slow calls wait.
pub struct DemoEngine<S> {
    source: S,
    pub(super) shared: Arc<Shared>,
}

impl<S: DemoSource> DemoEngine<S> {
    /// An engine over `source`, which starts nothing until the first call or listen.
    pub fn new(source: S) -> DemoEngine<S> {
        DemoEngine {
            source,
            shared: Arc::default(),
        }
    }

    /// Waits as long as `call` asks. The host drops a cancelled call's answer.
    fn slow(&self, call: &HalfCall) -> Result<Vec<u8>, PluginError> {
        let millis = read_slow_request(call.payload())?;
        if self.shared.wait_slow(call, millis) {
            Ok(Vec::new())
        } else {
            Err(PluginError::Cancelled)
        }
    }
}

impl<S: DemoSource> PlatformHalf for DemoEngine<S> {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    fn concurrency(&self) -> usize {
        CONCURRENCY
    }

    fn call(&self, call: HalfCall) {
        let answer = match call.method() {
            DEVICE_INFO => self
                .source
                .device_info()
                .map(|info| write_device_info(&info)),
            FAIL => Err(PluginError::Plugin {
                code: FAILURE_CODE,
                message: FAILURE.to_owned(),
            }),
            SLOW => self.slow(&call),
            NOTIFICATIONS_ACCESS => read_access_request(call.payload())
                .and_then(|ask| self.source.notifications_access(ask))
                .map(write_access),
            _ => Err(PluginError::UnknownMethod),
        };
        call.reply(answer);
    }

    fn cancel(&self, id: u64) {
        self.shared.cancel_slow(id);
    }

    fn listen(&self, events: HalfEvents) {
        self.shared.start_ticks(events);
    }

    fn unlisten(&self) {
        self.shared.end_ticks();
    }

    fn close(&self) {
        // First: a tick that is being sent holds up `end_ticks`, not the slow calls.
        self.shared.cancel_every_slow();
        self.shared.end_ticks();
    }
}

/// Ends the tick thread of a half that a host dropped with no close. It waits for nothing: a half
/// may drop on the UI thread.
impl<S> Drop for DemoEngine<S> {
    fn drop(&mut self) {
        self.shared.abandon_ticks();
    }
}

impl<S> fmt::Debug for DemoEngine<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (ticking, slow_calls) = self.shared.counts();
        f.debug_struct("DemoEngine")
            .field("ticking", &ticking)
            .field("slow_calls", &slow_calls)
            .finish_non_exhaustive()
    }
}
