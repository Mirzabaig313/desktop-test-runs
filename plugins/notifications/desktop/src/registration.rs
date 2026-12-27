//! What an app calls as it is uninstalled.

use std::fmt;

/// Takes away what the notifications left in Windows for the app `app_id`: the two keys in the
/// user's own part of the registry that the first notification wrote, and before them the plugin's
/// notifications, shown and scheduled, which would else come after the app is gone.
///
/// For an app's own uninstall step, on any thread; it waits for Windows. `app_id` is the id that the
/// app's window has. Where nothing is left it is `Ok`, and an app that posts afterwards writes the
/// keys again. Windows keeps a record of its own, with the user's choices for the app, which stays.
///
/// On every other system nothing is registered, and this does nothing.
///
/// # Errors
///
/// [`ForgetRegistrationError`]. What could be removed is gone then too, and another call goes on
/// from there.
///
/// ```no_run
/// use framebind_plugin_notifications_desktop::forget_registration;
///
/// if std::env::args().any(|argument| argument == "--uninstall") {
///     let is_gone = forget_registration("com.example.notes").is_ok();
///     std::process::exit(if is_gone { 0 } else { 1 });
/// }
/// ```
pub fn forget_registration(app_id: &str) -> Result<(), ForgetRegistrationError> {
    #[cfg(target_os = "windows")]
    {
        use crate::toast::WindowsToasts;
        use crate::toast_rules::identity::AppId;
        use crate::toast_surface::forget_app;

        let app = AppId::checked(app_id).ok_or(ForgetRegistrationError::BadAppId)?;
        forget_app(&WindowsToasts, &app).map_err(|_| ForgetRegistrationError::NotRemoved)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app_id;
        Ok(())
    }
}

/// Why [`forget_registration`] did not take everything away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ForgetRegistrationError {
    /// The app id is none that Windows takes: 1 to 128 of `A` to `Z`, `a` to `z`, `0` to `9`, `.`,
    /// `_` and `-`. No notification was ever posted under it.
    BadAppId,
    /// Windows refused to remove a notification or a key.
    NotRemoved,
}

impl fmt::Display for ForgetRegistrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ForgetRegistrationError::BadAppId => "the app id is none that Windows takes",
            ForgetRegistrationError::NotRemoved => {
                "Windows did not remove every notification and key of the app"
            }
        })
    }
}

impl std::error::Error for ForgetRegistrationError {}
