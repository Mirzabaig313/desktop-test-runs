use std::fmt;
#[cfg(target_vendor = "apple")]
use std::sync::Arc;

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_live_update::CHANNEL;
use framebind_plugin_live_update::platform::LiveUpdateEngine;

use crate::surface::AppleSurface;

/// The Live Updates plugin's platform half on Apple systems: a Live Activity on an iPhone that has
/// them on, and a notification elsewhere. Register it with `AppConfig::platform_half`. The [crate
/// docs](crate) say what each form shows, and what a locked screen shows.
///
/// One call runs at a time, in arrival order, so an end behind a show ends it. A call waits for the
/// system at most 2 seconds for a notification and 10 for a Live Activity. `Debug` shows counts,
/// never a text.
///
/// Off Apple systems every call is answered with `PluginError::Missing`, as if no half were
/// registered.
pub struct LiveUpdateHalf {
    /// `None` where this crate has no live statuses.
    engine: Option<LiveUpdateEngine<AppleSurface>>,
    on_close: OnClose,
}

/// Tells a surface that its half closes, before the engine starts the last removal. Runs in the
/// half's `close` and again in its drop, on the thread every half shares, so it must not wait.
pub(crate) type OnClose = Box<dyn Fn() + Send + Sync>;

impl LiveUpdateHalf {
    /// Asks and starts nothing until the first call.
    pub fn new() -> LiveUpdateHalf {
        LiveUpdateHalf::with_surface(system_surface())
    }

    pub(crate) fn with_surface(surface: Option<AppleSurface>) -> LiveUpdateHalf {
        LiveUpdateHalf {
            on_close: surface
                .as_ref()
                .map_or_else(|| Box::new(|| {}) as OnClose, AppleSurface::on_close),
            engine: surface.map(LiveUpdateEngine::new),
        }
    }
}

impl Default for LiveUpdateHalf {
    fn default() -> LiveUpdateHalf {
        LiveUpdateHalf::new()
    }
}

#[cfg(target_vendor = "apple")]
fn system_surface() -> Option<AppleSurface> {
    use framebind_notice_center::Notices;

    use crate::notice::{LiveOwner, NAMES};

    // Refused only in an app with more plugins that post than there is room for.
    let notices = Notices::new(NAMES, Arc::new(LiveOwner)).ok()?;
    #[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
    let activities = Some(Arc::new(crate::shim::SwiftActivities::new()) as _);
    #[cfg(not(all(target_os = "ios", not(target_abi = "macabi"))))]
    let activities = None;
    Some(AppleSurface::new(notices, activities))
}

#[cfg(not(target_vendor = "apple"))]
fn system_surface() -> Option<AppleSurface> {
    None
}

impl PlatformHalf for LiveUpdateHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    fn concurrency(&self) -> usize {
        self.engine
            .as_ref()
            .map_or(1, |engine| engine.concurrency())
    }

    fn call(&self, call: HalfCall) {
        match &self.engine {
            Some(engine) => engine.call(call),
            None => call.reply(Err(PluginError::Missing)),
        }
    }

    fn cancel(&self, id: u64) {
        if let Some(engine) = &self.engine {
            engine.cancel(id);
        }
    }

    fn listen(&self, events: HalfEvents) {
        if let Some(engine) = &self.engine {
            engine.listen(events);
        }
    }

    fn unlisten(&self) {
        if let Some(engine) = &self.engine {
            engine.unlisten();
        }
    }

    fn unrun(&self, call: HalfCall) {
        if let Some(engine) = &self.engine {
            engine.unrun(call);
        }
    }

    fn close(&self) {
        (self.on_close)();
        if let Some(engine) = &self.engine {
            engine.close();
        }
    }
}

/// A half that no host closed is closed by its engine's drop, which comes after this.
impl Drop for LiveUpdateHalf {
    fn drop(&mut self) {
        (self.on_close)();
    }
}

impl fmt::Debug for LiveUpdateHalf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveUpdateHalf")
            .field("engine", &self.engine)
            .finish_non_exhaustive()
    }
}
