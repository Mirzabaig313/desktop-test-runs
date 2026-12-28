//! The Live Updates plugin's platform half for desktop systems: on Linux a notification of the
//! desktop portal (`org.freedesktop.portal.Notification`, over the session bus), on Windows an icon
//! in the notification area and the taskbar button's progress. On other systems the crate builds,
//! and its half answers every call as if none were registered.
//!
//! An app registers one [`LiveUpdateHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_live_update`, which asks:
//!
//! ```ignore
//! framebind_desktop::app!(|| {
//!     use framebind_desktop::AppConfig;
//!     use framebind_plugin_live_update_desktop::LiveUpdateHalf;
//!     AppConfig::new(root).platform_half(LiveUpdateHalf::new())
//! });
//! ```
//!
//! The README says what an app installs, what it does at lock and at quit, and what else can stay.
//!
//! # On Linux
//!
//! - **Lock screen.** Linux has no certain way to keep one notification off the lock screen: the
//!   portal has a hint for it, which a desktop may ignore. **A live update left at
//!   `LockScreen::Hidden`, the default, is posted all the same, and a locked screen can show it:**
//!   its title with that hint, and never its text, also on the unlocked screen. So put nothing in a
//!   title that must not show on a locked screen. `ShownUnlessUserHidesContent` posts the title and
//!   the text with the hint to hide the content, and `public_title` is not used.
//! - **A show** posts the title and the text: no chip text, no progress and no countdown. With no
//!   session bus, no portal, or a portal that refuses the app, it is answered as with notifications
//!   off.
//! - **A desktop may show nothing and not say so:** the portal answers a post before the desktop
//!   took it. GNOME drops the notifications of a program whose app id it does not know, so the app
//!   installs `<app id>.desktop`.
//! - **An end** removes a notification, not a history of it. A desktop that keeps expired ones, or
//!   a log, can still list the title and the text after
//!   [`end_all`](framebind_plugin_live_update::end_all). GNOME writes both to the disk until the
//!   end, and shows them again after a login when the app was killed. An end reaches only what was
//!   posted under the app id that the program has now.
//! - **What a show posts** goes to the portal and to the desktop's notification server. Every `<`
//!   is posted as `‹`, so a server that reads markup finds none. The texts are borrowed from the
//!   call, which is wiped, and a changed copy is wiped too. The message that `zbus` builds from
//!   them is freed without a wipe. Nothing is logged.
//!
//! # On Windows
//!
//! - **One icon in the notification area** has the title of the live update that started last as
//!   its tooltip, and the taskbar's button shows a progress bar. With no visible window of the app
//!   a first show is refused as `Refusal::NotificationsOff`.
//! - **On Windows 11 a first show also raises a balloon,** unless the live update is
//!   `LockScreen::Hidden`, the default. It holds `public_title` or the program file's name, **never
//!   the title or the text:** whether a balloon that comes under "do not disturb" goes with the
//!   live update's end is not known. Windows 10 gets none, since it would keep it in the
//!   Notification Center.
//! - **Windows remembers the first and the last tooltip of an icon in the user's registry,** so
//!   both are the program file's name. **An app that is killed leaves its icon, and its last title
//!   can stay in the registry:** choose titles that may stay.
//! - **An end** is answered as done once Windows carried it out. A call waits for Explorer, for
//!   seconds when that hangs, never on the UI thread; `close` waits at most 250 ms.
#![deny(unsafe_code)]
#![warn(missing_docs)]

mod half;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod portal_notice;

pub use half::LiveUpdateHalf;

#[cfg(test)]
mod tests;

#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "the calls to Windows: the notification area, the taskbar's COM object, the app's \
              window and the registry"
)]
mod tray;
#[cfg(any(test, target_os = "windows"))]
mod tray_rules;
#[cfg(any(test, target_os = "windows"))]
mod tray_surface;
