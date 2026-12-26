//! The Live Updates plugin's platform half for desktop systems: on Linux a notification of the
//! desktop portal (`org.freedesktop.portal.Notification`, over the session bus), on Windows an icon
//! in the notification area and the taskbar button's progress. The twin of the Kotlin class
//! `LiveUpdatePlugin`, on the same channel and wire.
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
//! On other systems the crate builds, and its half answers every call as with no half.
//!
//! # On Linux
//!
//! **Lock screen.** Linux has no certain way to keep one notification off the lock screen: the
//! portal has a hint for it, which a desktop may ignore, as GNOME does, and a portal of the
//! interface's version 1 has none. **A live update left at `LockScreen::Hidden`, the default, is
//! posted all the same, and a locked screen can show it:** its title with that hint, and never its
//! text, on the unlocked screen either. A title that must not show on a locked screen does not go
//! in a live update. `ShownUnlessUserHidesContent` posts the title and the text with the hint to
//! hide the content, and `public_title` is not used.
//!
//! What the calls do:
//!
//! - **A show** posts one notification with the title and the text: no chip text, no progress and
//!   no countdown. A later show replaces it. The first is of normal priority and the later ones of
//!   low, for which a desktop can leave the banner out.
//! - **An end** asks the portal for the removal, and once more a second later, since a removal can
//!   overtake the post before it. It is held back until the post is half a second old, since the
//!   GTK and the KDE portal lose one for good that is removed sooner. One that fails is made again
//!   while the app runs.
//! - **`access`** says that notifications are on, since the portal tells no app whether its own
//!   show, and that promotion is unsupported. `request_notifications` asks nobody, and
//!   `open_promotion_settings` opens nothing.
//! - With no session bus, no portal, or a portal that refuses the app, a show is answered as with
//!   notifications off.
//!
//! **A desktop may show nothing and not say so.** The portal answers a post before the desktop took
//! it. GNOME drops the notifications of a program whose app id it does not know, and the show has
//! succeeded all the same. The app installs `<app id>.desktop`, and the host sets the app id, which
//! the half tells the portal (`xdg-desktop-portal` 1.19.4 and later).
//!
//! **What an end does not reach.** The portal removes a notification, not a history of it. A
//! desktop that keeps expired ones, or a log, can still list the title and the text after
//! [`end_all`](framebind_plugin_live_update::end_all). Plasma keeps none of low priority by
//! default, so there every post is of low priority. GNOME writes the title and the text to the disk
//! until the end, and shows them again after a login when the app was killed. An end reaches only
//! what was posted under the app id that the program has now. The README says what an app does at
//! lock and at quit, and what else can stay.
//!
//! **What leaves the app.** What a show posts goes to the portal and to the desktop's notification
//! server. A `<` that could start a tag is posted as `‹`, so a server that reads markup in a text
//! finds none. The texts are borrowed from the call, which is wiped, and a changed copy is wiped
//! too. The message that `zbus` builds from them is freed without a wipe. Nothing is logged.
//!
//! **Threads.** The thread that calls runs the connection. There is one connection while a
//! notification may be on screen, and none at rest. One more thread, `framebind-live-late`, starts
//! only when the portal did not answer a post within 2,000 ms: it waits for that answer, so that a
//! post which lands after its live update ended is removed. There is one for each of the four live
//! updates at most, and each ends with the answer or the half's close.
//!
//! # On Windows
//!
//! One icon in the notification area has the title of the live update that started last as its
//! tooltip, and the taskbar's button shows a progress bar. On Windows 11 a first show also raises a
//! balloon, unless the live update is `LockScreen::Hidden`, the default. It holds `public_title` or
//! the program file's name, **never the title or the text:** whether one that comes under "do not
//! disturb" goes with the live update's end is not known. **Windows 10 gets no balloon:** it would keep
//! one in the Notification Center.
//!
//! An end takes the title out of the tooltip, deletes the icon when no other live update goes on, and
//! is answered as done once Windows carried that out. Windows remembers the first and the last tooltip
//! of an icon in the user's registry, so both are the program file's name. **An app that is killed
//! leaves its icon, and its last title can stay in the registry:** choose titles that may stay.
//!
//! With no visible window of the app a first show is refused as `Refusal::NotificationsOff`. A call
//! waits for Explorer, for seconds when that hangs, on a thread of the plugin's and never on the UI
//! thread; `close` waits 250 ms at most. The README has the limits.
#![deny(unsafe_code)]
#![warn(missing_docs)]

mod half;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(any(test, target_os = "linux"))]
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
