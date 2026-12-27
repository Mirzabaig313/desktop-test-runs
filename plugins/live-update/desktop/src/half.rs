//! The Live Updates plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, over
//! the shared engine and this system's notifications.

use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_live_update::CHANNEL;
use framebind_plugin_live_update::platform::LiveUpdateEngine;

#[cfg(target_os = "linux")]
use crate::portal::PortalSurface as Surface;
#[cfg(target_os = "windows")]
use crate::tray::WindowsSurface as Surface;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
use no_surface::NoSurface as Surface;

/// The Live Updates plugin's platform half on desktop systems, over the desktop portal's
/// notifications on Linux and the notification area and the taskbar on Windows; the twin of the
/// Kotlin class `LiveUpdatePlugin`. An app registers it in its `app!` line with
/// `AppConfig::platform_half`, beside the Rust half `framebind_plugin_live_update`. The crate docs
/// say what each call does here, and what a locked screen shows.
///
/// One call runs at a time, in arrival order, so an end behind a show ends it. On Linux a show and
/// an end wait for the desktop at most 2 seconds each, and up to half a second more for each
/// connection that they end; on Windows they wait for Explorer, which sets the limit itself.
/// `Debug` shows counts, never a text.
///
/// On other systems the half has no live statuses, and every call is answered as with no half
/// (`PluginError::Missing`).
pub struct LiveUpdateHalf {
    /// `None` where this crate has no live statuses.
    engine: Option<LiveUpdateEngine<Surface>>,
    on_close: OnClose,
}

/// Tells a surface that its half closes, before the engine starts the last removal. It runs in the
/// half's `close` and again in its drop, on the thread every half shares, so it waits for nothing.
pub(crate) type OnClose = Box<dyn Fn() + Send + Sync>;

impl LiveUpdateHalf {
    /// A half over the system's notifications. It asks and starts nothing until the first call.
    pub fn new() -> LiveUpdateHalf {
        LiveUpdateHalf::with_surface(system_surface())
    }

    /// A half over `surface`; with `None` it answers every call `Missing`.
    pub(crate) fn with_surface(surface: Option<(Surface, OnClose)>) -> LiveUpdateHalf {
        let (surface, on_close) = match surface {
            Some((surface, on_close)) => (Some(surface), on_close),
            None => (None, Box::new(|| {}) as OnClose),
        };
        LiveUpdateHalf {
            engine: surface.map(LiveUpdateEngine::new),
            on_close,
        }
    }
}

impl Default for LiveUpdateHalf {
    fn default() -> LiveUpdateHalf {
        LiveUpdateHalf::new()
    }
}

#[cfg(target_os = "linux")]
fn system_surface() -> Option<(Surface, OnClose)> {
    let surface = Surface::new();
    let on_close = surface.on_close();
    Some((surface, on_close))
}

/// The surface needs no word of the close: an end that comes takes back what overlaps it.
#[cfg(target_os = "windows")]
fn system_surface() -> Option<(Surface, OnClose)> {
    let surface = Surface::new(crate::tray::WindowsTray);
    Some((surface, Box::new(|| {})))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn system_surface() -> Option<(Surface, OnClose)> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod no_surface {
    use framebind_core::plugin::PluginError;
    use framebind_plugin_live_update::Access;
    use framebind_plugin_live_update::platform::{
        LatePost, LiveSurface, OnAccess, PostedContent, Removal, ShowReply,
    };

    /// The live statuses of a system this crate has none for: no value of it exists.
    pub(crate) enum NoSurface {}

    impl LiveSurface for NoSurface {
        fn access(&self) -> Result<Access, PluginError> {
            match *self {}
        }

        fn request_notifications(&self, _on_access: OnAccess) {
            match *self {}
        }

        fn open_promotion_settings(&self) -> Result<bool, PluginError> {
            match *self {}
        }

        fn keeps_off_lock_screen(&self) -> bool {
            match *self {}
        }

        fn show(
            &self,
            _slot: usize,
            _is_first: bool,
            _content: &PostedContent<'_>,
            _late: LatePost,
        ) -> Result<ShowReply, PluginError> {
            match *self {}
        }

        fn end(&self, _slot: usize) -> Result<Removal, PluginError> {
            match *self {}
        }

        fn end_all(&self) -> Result<Removal, PluginError> {
            match *self {}
        }
    }
}

impl PlatformHalf for LiveUpdateHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    /// The engine's: one call at a time.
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
