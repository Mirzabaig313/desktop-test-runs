//! The Live Updates plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, over
//! the shared engine and the system's live statuses.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_live_update::CHANNEL;
use framebind_plugin_live_update::platform::LiveUpdateEngine;

use crate::surface::AppleSurface;

/// The Live Updates plugin's platform half on Apple systems: a Live Activity on an iPhone that has
/// them on, and a notification elsewhere. The twin of the Kotlin class `LiveUpdatePlugin`. An app
/// registers it in its `app!` line with `AppConfig::platform_half`, beside the Rust half
/// `framebind_plugin_live_update`. The crate docs say what each call does here, and what a locked
/// screen shows.
///
/// One call runs at a time, in arrival order, so an end behind a show ends it. No call waits on the
/// main thread. A call waits for the system at most 2 seconds for a notification and 10 for a Live
/// Activity. `Debug` shows counts, never a text.
///
/// Off Apple systems the half has no live statuses, and every call is answered as with no half
/// (`PluginError::Missing`).
pub struct LiveUpdateHalf {
    /// `None` where this crate has no live statuses.
    engine: Option<LiveUpdateEngine<AppleSurface>>,
    /// Set as the half closes, before the engine starts its removal: a show that waits for the main
    /// thread then posts nothing.
    closing: Arc<AtomicBool>,
}

impl LiveUpdateHalf {
    /// A half over the system's live statuses. It asks and starts nothing until the first call.
    pub fn new() -> LiveUpdateHalf {
        LiveUpdateHalf::with_surface(system_surface())
    }

    /// A half over `surface`; with `None` it answers every call `Missing`.
    pub(crate) fn with_surface(surface: Option<AppleSurface>) -> LiveUpdateHalf {
        LiveUpdateHalf {
            closing: surface
                .as_ref()
                .map(AppleSurface::closing)
                .unwrap_or_default(),
            engine: surface.map(LiveUpdateEngine::new),
        }
    }
}

impl Default for LiveUpdateHalf {
    fn default() -> LiveUpdateHalf {
        LiveUpdateHalf::new()
    }
}

/// Notifications, and on an iPhone Live Activities.
#[cfg(target_vendor = "apple")]
fn system_surface() -> Option<AppleSurface> {
    use crate::notifier::Notifier;

    let notifier = Notifier::new(
        Arc::new(crate::notices::SystemCenter),
        crate::notices::posts(),
    );
    #[cfg(all(target_os = "ios", not(target_abi = "macabi")))]
    let activities = Some(Arc::new(crate::shim::SwiftActivities::new()) as _);
    #[cfg(not(all(target_os = "ios", not(target_abi = "macabi"))))]
    let activities = None;
    Some(AppleSurface::new(notifier, activities))
}

/// None: this crate has Apple's live statuses only.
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
        self.closing.store(true, Ordering::SeqCst);
        if let Some(engine) = &self.engine {
            engine.close();
        }
    }
}

/// A half that no host closed is closed by its engine's drop, which comes after this.
impl Drop for LiveUpdateHalf {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::SeqCst);
    }
}

impl fmt::Debug for LiveUpdateHalf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveUpdateHalf")
            .field("engine", &self.engine)
            .finish_non_exhaustive()
    }
}
