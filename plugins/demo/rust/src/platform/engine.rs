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

/// A [`SLOW`] and an access request with its dialog up each hold a thread. At 1 they would hold
/// back every other call.
const CONCURRENCY: usize = 4;

const FAILURE_CODE: i32 = 7;
const FAILURE: &str = "demo failure";

/// The platform's values the demo half answers with.
///
/// The engine calls both methods on a call's worker thread, with no lock held. Two may run at once,
/// and the thread may be another one each time, so a source must not rely on anything it set up on
/// the thread, such as a COM apartment. A cancelled call's method runs to its end, and its answer
/// is dropped.
///
/// An error is the call's answer: [`PluginError::Missing`] where the platform has none.
pub trait DemoSource: Send + Sync + 'static {
    /// The device's model, the OS version and the app's version, each empty when the platform does
    /// not give it. The reply cuts a longer string to 256 bytes.
    fn device_info(&self) -> Result<DeviceInfo, PluginError>;

    /// The state of the permission to post notifications. With `ask` it is the state after the
    /// system's dialog, if one is needed. This may block until the user answers.
    fn notifications_access(&self, ask: bool) -> Result<PermissionState, PluginError>;
}

/// A [`PlatformHalf`] over a [`DemoSource`]. A platform's half forwards its calls and hooks to it.
///
/// - [`DEVICE_INFO`] and [`NOTIFICATIONS_ACCESS`] answer what the source gives.
/// - [`FAIL`] and [`SLOW`] are the engine's own. A slow call holds its thread until the time
///   passed, or until a cancel or the close.
/// - While the app listens, a [`TICK`](super::TICK) goes out each
///   [`TICK_INTERVAL_MS`](super::TICK_INTERVAL_MS), counted from 1, from one thread named
///   `framebind-demo-tick`.
///
/// `listen`, `unlisten` and `close` wait for a tick that is being sent, so no tick of an earlier
/// listen goes out after them.
pub struct DemoEngine<S> {
    source: S,
    pub(super) shared: Arc<Shared>,
}

impl<S: DemoSource> DemoEngine<S> {
    /// An engine over `source`. It starts nothing until the first call or listen.
    pub fn new(source: S) -> DemoEngine<S> {
        DemoEngine {
            source,
            shared: Arc::default(),
        }
    }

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
        // Before the ticks, as `end_ticks` may wait for one being sent.
        self.shared.cancel_every_slow();
        self.shared.end_ticks();
    }
}

/// Ends the tick thread of a half that the host dropped without a close. It does not wait, as a
/// half may drop on the UI thread.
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
