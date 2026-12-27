//! The notifications plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, over
//! the shared engine and this system's notifications.

use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, HalfEvents, PlatformHalf, PluginError};
use framebind_plugin_notifications::CHANNEL;
use framebind_plugin_notifications::platform::NoticeEngine;

#[cfg(target_os = "linux")]
use crate::portal::PortalSurface as Surface;
#[cfg(target_os = "windows")]
use crate::toast::WindowsSurface as Surface;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
use no_surface::NoSurface as Surface;

/// The notifications plugin's platform half on desktop systems, over the desktop portal's
/// notifications on Linux and over toasts on Windows. An app registers it in its `app!` line with `AppConfig::platform_half`,
/// beside the Rust half `framebind_plugin_notifications`. The crate docs say what each call does
/// here, and what a locked screen shows.
///
/// One call runs at a time, in arrival order, so a clear behind a show removes it. On Linux a call
/// waits for the desktop at most 2 seconds, and up to half a second more for each connection that it
/// ends. A show of an app that listens can wait 1 second more, for the app's name on the bus. On
/// Windows a removal is looked at for at most 2 seconds, and a call that Windows does not answer is
/// given up on after 5.
/// The close removes nothing but what a clear or a remove still owes, and waits for that at most
/// 250 ms. `Debug` shows counts, never a text.
///
/// On Linux, while the app listens for taps, one thread and one connection of the half's wait for them; in an
/// app that the session bus started, from the start to the close.
///
/// On other systems the half has no notifications, and every call is answered as with no half
/// (`PluginError::Missing`).
pub struct NotificationsHalf {
    /// `None` where this crate has no notifications.
    engine: Option<NoticeEngine<Surface>>,
}

impl NotificationsHalf {
    /// A half over the system's notifications. On Linux it asks and starts nothing until the first call
    /// or listen, but in a program that the session bus started for a tap: there it takes the app's name
    /// on the bus as soon as the host set the app's id. On Windows a thread waits for the app's id and
    /// offers the app's class for taps, where an earlier run posted.
    pub fn new() -> NotificationsHalf {
        NotificationsHalf {
            engine: system_engine(),
        }
    }

    /// A half over `engine`; with `None` it answers every call `Missing`.
    #[cfg(test)]
    pub(crate) fn over(engine: Option<NoticeEngine<Surface>>) -> NotificationsHalf {
        NotificationsHalf { engine }
    }
}

impl Default for NotificationsHalf {
    fn default() -> NotificationsHalf {
        NotificationsHalf::new()
    }
}

#[cfg(target_os = "linux")]
fn system_engine() -> Option<NoticeEngine<Surface>> {
    Some(NoticeEngine::new(Surface::new))
}

#[cfg(target_os = "windows")]
fn system_engine() -> Option<NoticeEngine<Surface>> {
    use crate::toast::WindowsToasts;
    use crate::toast_surface::ToastSurface;

    Some(NoticeEngine::new(|taps| {
        ToastSurface::new(WindowsToasts, taps)
    }))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn system_engine() -> Option<NoticeEngine<Surface>> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod no_surface {
    use framebind_plugin_notifications::platform::{
        LatePost, NoticeSurface, PostAnswer, PostedNotification, Removal, SurfaceError,
        SystemAbilities,
    };
    use framebind_plugin_notifications::{NotificationId, PermissionState};

    /// The notifications of a system this crate has none for: no value of it exists.
    pub(crate) enum NoSurface {}

    impl NoticeSurface for NoSurface {
        fn abilities(&self) -> SystemAbilities {
            match *self {}
        }

        fn access(&self) -> Result<PermissionState, SurfaceError> {
            match *self {}
        }

        fn show(
            &self,
            _id: NotificationId,
            _notification: &PostedNotification<'_>,
            _late: LatePost,
        ) -> Result<PostAnswer, SurfaceError> {
            match *self {}
        }

        fn remove_shown(&self, _ids: &[NotificationId]) -> Result<Removal, SurfaceError> {
            match *self {}
        }

        fn remove_scheduled(&self, _ids: &[NotificationId]) -> Result<(), SurfaceError> {
            match *self {}
        }
    }
}

/// Every method is the engine's.
impl PlatformHalf for NotificationsHalf {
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
