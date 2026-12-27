//! The calls to Windows behind the notifications: toasts of `Windows.UI.Notifications`, the app's
//! id and window, the user's registry and the settings page.
//!
//! Every call is made by the thread that asks, never the UI thread, and is over when it returns. What
//! stays is the process's use of COM ([`apartment::keep_com`]) and, until it is revoked, the class
//! that Windows calls for a tap ([`activator`]). An error of Windows is dropped where it comes up, since its message
//! could quote what was posted.

use std::sync::Arc;
use std::time::{Duration, Instant};

use framebind_plugin_notifications::NotificationId;

use crate::toast_rules::content::Toast;
use crate::toast_rules::identity::{AppId, ClassId, NoRegistry, UserRegistry};
use crate::toast_surface::{NoToast, ToastSurface, Toasts, Waiting};
use crate::toast_taps::{ServedClass, TapDoor};

mod activator;
mod apartment;
mod history;
mod identity;
mod post;
mod registry;
mod settings;
mod window;

/// The plugin's surface on Windows.
pub(crate) type WindowsSurface = ToastSurface<WindowsToasts>;

/// This Windows. It holds nothing.
pub(crate) struct WindowsToasts;

impl From<windows::core::Error> for NoToast {
    fn from(_: windows::core::Error) -> NoToast {
        NoToast
    }
}

impl UserRegistry for WindowsToasts {
    fn read(&self, key: &str, value: Option<&str>) -> Option<String> {
        registry::read(key, value)
    }

    fn write(&self, key: &str, value: Option<&str>, text: &str) -> Result<(), NoRegistry> {
        registry::write(key, value, text)
    }

    fn remove_key(&self, key: &str) -> Result<(), NoRegistry> {
        registry::remove_key(key)
    }
}

impl Toasts for WindowsToasts {
    fn app_id(&self) -> Option<String> {
        identity::app_id()
    }

    fn window_title(&self) -> Option<String> {
        window::app_title()
    }

    /// `None` too for a path that is no Unicode, which a registry's text cannot name.
    fn program_path(&self) -> Option<String> {
        std::env::current_exe()
            .ok()?
            .into_os_string()
            .into_string()
            .ok()
    }

    fn new_class(&self) -> Option<ClassId> {
        identity::new_class()
    }

    fn is_on(&self, app: &AppId) -> Result<bool, NoToast> {
        post::is_on(app)
    }

    fn show(&self, app: &AppId, toast: &Toast<'_>) -> Result<(), NoToast> {
        post::show(app, toast)
    }

    fn schedule(&self, app: &AppId, toast: &Toast<'_>, after_ms: u32) -> Result<(), NoToast> {
        post::schedule(app, toast, after_ms)
    }

    fn remove(&self, app: &AppId, id: NotificationId) -> Result<(), NoToast> {
        history::remove(app, id)
    }

    fn remove_every(&self, app: &AppId) -> Result<(), NoToast> {
        history::remove_every(app)
    }

    fn shown(&self, app: &AppId) -> Result<Vec<NotificationId>, NoToast> {
        history::shown(app)
    }

    fn unschedule(&self, app: &AppId, ids: &[NotificationId]) -> Result<Vec<Waiting>, NoToast> {
        history::unschedule(app, ids)
    }

    fn open_settings(&self) -> Result<(), NoToast> {
        settings::open()
    }

    fn serve(&self, class: ClassId, door: Arc<dyn TapDoor>) -> Result<ServedClass, NoToast> {
        activator::serve(class, door)
    }

    fn revoke(&self, served: ServedClass) {
        activator::revoke(served);
    }

    fn raise_window(&self) {
        window::raise();
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn pause(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

#[cfg(test)]
mod tests;
