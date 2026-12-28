use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_notifications::CHANNEL;
use framebind_plugin_notifications::platform::NoticeEngine;

use crate::surface::AppleSurface;

/// The notifications plugin's platform half on Apple systems, over the app's notification center.
/// Register it with `AppConfig::platform_half`. The [crate docs](crate) say what a locked screen
/// shows and what a `clear` reaches.
///
/// One call runs at a time, in arrival order, so a clear behind a show removes it. A call waits for
/// the system at most 2 seconds for each thing it asks. The close removes only what a clear or a
/// remove still owes, and waits for that at most 250 ms. `Debug` shows counts, never a text.
///
/// In a program with no bundle identifier, and off Apple systems, every call is answered with
/// `PluginError::Missing`, as if no half were registered.
pub struct NotificationsHalf {
    /// `None` where this program has no notification center.
    engine: Option<NoticeEngine<AppleSurface>>,
}

impl NotificationsHalf {
    /// Posts and removes nothing until the first call.
    ///
    /// Where the app has no delegate of its own for the center it sets one, at once when it is made
    /// on the main thread. Made there before the app's launch ends, it hears of the tap that
    /// started the app.
    pub fn new() -> NotificationsHalf {
        NotificationsHalf {
            engine: system_engine(),
        }
    }

    #[cfg(test)]
    pub(crate) fn over(engine: Option<NoticeEngine<AppleSurface>>) -> NotificationsHalf {
        NotificationsHalf { engine }
    }
}

impl Default for NotificationsHalf {
    fn default() -> NotificationsHalf {
        NotificationsHalf::new()
    }
}

#[cfg(target_vendor = "apple")]
fn system_engine() -> Option<NoticeEngine<AppleSurface>> {
    use std::sync::Arc;

    use framebind_notice_center::Notices;

    use crate::notice::{NAMES, NotificationsOwner};

    let owner = Arc::new(NotificationsOwner::default());
    // Refused only in an app with more plugins that post than there is room for.
    let notices = Notices::new(NAMES, Arc::clone(&owner) as _).ok()?;
    let has_center = notices.has_center();
    has_center.then(|| NoticeEngine::new(|taps| AppleSurface::new(notices, &owner, taps)))
}

#[cfg(not(target_vendor = "apple"))]
fn system_engine() -> Option<NoticeEngine<AppleSurface>> {
    None
}

impl PlatformHalf for NotificationsHalf {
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
        if let Some(engine) = &self.engine {
            engine.close();
        }
    }
}

impl fmt::Debug for NotificationsHalf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NotificationsHalf")
            .field("engine", &self.engine)
            .finish()
    }
}
